//! Who an MCP call is made for (README "MCP"). A person connects an AI app by signing in (OAuth), or makes a personal
//! access token; both happen in the MCP portal. Every other portal checks them here, without calling anyone:
//!
//! - The MCP portal signs short access tokens with an Ed25519 key. Its public keys, every organization's MCP settings
//!   and the connections (personal tokens as a SHA-256 hash, revoked connections) travel as `mcp.access.snapshot`.
//!   RabbitMQ lets only the MCP portal publish `mcp.*`, so a portal can believe them.
//! - A token names a person, one organization and read or write, never a role: each call looks the person up in this
//!   portal's own members, so a removed member, a lost portal or a suspended organization stops working at once.
//! - What a token may do is never more than the person may do in the portal's web app, and may be less.

use crate::auth::{Auth, User};
use crate::catalog::catalog;
use crate::config::Config;
use crate::events::{Envelope, OUTBOX};
use crate::http::AppState;
use crate::records::Records;
use crate::tenancy::{self, OrgAccess};
use futures::TryStreamExt;
use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, decode_header,
};
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::error::Error;
use mongodb::{IndexModel, options::IndexOptions};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// Keys, settings and connections, from the MCP portal.
pub const EVENT: &str = "mcp.access.snapshot";
/// The MCP portal asks every portal for its tools (`<portal>.mcp-tools.snapshot` answers).
pub const TOOLS_REQUEST: &str = "mcp.tool-requests.created";
pub const KEYS: &str = "_mcp_keys";
pub const GRANTS: &str = "_mcp_grants";
pub const SETTINGS: &str = "_mcp_settings";

pub const SCOPE_READ: &str = "mcp:read";
pub const SCOPE_WRITE: &str = "mcp:write";
/// How a personal access token starts, so it is recognized (and found by secret scanners).
pub const TOKEN_PREFIX: &str = "dash_pat_";
/// How long a signed access token works, in seconds.
pub const ACCESS_TTL: u64 = 600;

/// Who a call is made for.
#[derive(Debug, Clone)]
pub enum Caller {
    /// The platform's operator (`MCP_TOKEN` of this portal's server): any organization, as `mcp@<portal>`.
    Operator,
    /// A signed-in person, in one organization.
    Person(std::sync::Arc<Person>),
}

/// The person behind a connection, looked up for this call.
#[derive(Debug, Clone)]
pub struct Person {
    pub user: User,
    /// The one organization the connection is for, with the person's role there now.
    pub access: OrgAccess,
    /// May this call change data: what was granted, unless the organization is in read-only mode.
    pub write: bool,
    /// The organization allows AI apps only to read.
    pub read_only: bool,
    /// Tools the organization switched off here ([`OrgSettings::blocks`]).
    pub blocked: Vec<String>,
    /// How far the person may go in this portal at all ([`crate::access`]).
    pub limits: crate::access::Limits,
    /// Calls the person may make here per hour.
    pub per_hour: u32,
    /// Id of the connection or personal token.
    pub connection: String,
    /// Name of the AI app or personal token.
    pub client: String,
}

impl Person {
    /// An owner or admin of the organization: they see every record, as in the web app.
    pub fn manages(&self) -> bool {
        !crate::http::limited(&self.user, &self.access)
    }
}

/// Who in an organization may connect AI apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    /// Owners and admins.
    #[default]
    Admins,
    /// Every member, with their own access.
    Everyone,
}

/// An organization's MCP settings; an organization that never saved any has the default ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OrgSettings {
    /// AI apps may be used at all.
    pub enabled: bool,
    /// AI apps may only read, whatever they were granted.
    pub read_only: bool,
    /// The portals AI apps may use; `None` is every portal.
    pub portals: Option<Vec<String>>,
    /// Tools AI apps may not use: `crm.delete_record` in one portal, `*.delete_record` in every one.
    pub blocked_tools: Vec<String>,
    pub who: Who,
    /// Calls per person, portal and hour.
    pub per_hour: u32,
    /// Hosts AI apps may send people back to (`claude.ai`); empty allows every app.
    pub trusted_hosts: Vec<String>,
    pub version: i64,
}

impl Default for OrgSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            read_only: false,
            portals: None,
            blocked_tools: Vec::new(),
            who: Who::Admins,
            per_hour: 1000,
            trusted_hosts: Vec::new(),
            version: 0,
        }
    }
}

impl OrgSettings {
    /// The tools of `portal` that are switched off.
    pub fn blocks(&self, portal: &str) -> Vec<String> {
        self.blocked_tools
            .iter()
            .filter_map(|t| t.split_once('.'))
            .filter(|(p, _)| *p == "*" || *p == portal)
            .map(|(_, tool)| tool.to_owned())
            .collect()
    }

    /// Why `access` may not use AI apps in `portal`, if they may not.
    pub fn problem(&self, portal: &str, access: &OrgAccess, admin: bool) -> Option<String> {
        if !self.enabled {
            return Some(format!("{} has turned AI apps (MCP) off.", access.name));
        }
        if self
            .portals
            .as_ref()
            .is_some_and(|p| !p.iter().any(|p| p == portal))
        {
            let name = catalog().app(portal).map_or(portal, |a| a.name.as_str());
            return Some(format!("{} does not allow AI apps in {name}.", access.name));
        }
        let plain = ["member", crate::access::MANAGER].contains(&access.role.as_str());
        if self.who == Who::Admins && !admin && plain {
            return Some(format!(
                "Only owners and admins of {} may use AI apps. Ask one of them to allow it for everyone.",
                access.name
            ));
        }
        None
    }
}

/// A connection or personal token as every portal knows it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub id: String,
    pub org: String,
    pub email: String,
    #[serde(default)]
    pub name: String,
    /// The AI app's or token's name.
    #[serde(default)]
    pub client: String,
    pub portals: Vec<String>,
    pub write: bool,
    /// SHA-256 of a personal token; none for a connection, whose access tokens are signed.
    #[serde(default)]
    pub hash: Option<String>,
    /// Milliseconds since 1970.
    pub expires_at: i64,
    #[serde(default)]
    pub revoked: bool,
    pub version: i64,
}

/// SHA-256 of a secret in hex: tokens and codes are 256 random bits, so a plain hash is enough to keep them safe.
pub fn hash(secret: &str) -> String {
    use std::fmt::Write;
    Sha256::digest(secret.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// The address an AI client connects to in portal `id`, and the only audience its access tokens have.
pub fn resource(cfg: &Config, id: &str) -> String {
    format!("{}/mcp", cfg.app_url(id))
}

/// Who signs access tokens and where people sign in to connect an app: the MCP portal.
pub fn issuer(cfg: &Config) -> String {
    cfg.app_url("mcp")
}

/// The person `email` as MCP sees them. Being a platform admin never counts: this portal cannot hear when someone
/// stops being one, and a connection outlives the sign-in. Only the development sign-in keeps it.
pub fn plain_user(auth: &Auth, email: &str, name: &str) -> User {
    User {
        email: email.to_owned(),
        name: name.to_owned(),
        admin: matches!(auth, Auth::Dev(u) if u.email == email),
    }
}

// Signing

/// What an access token says.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub iss: String,
    pub aud: String,
    /// The person's email.
    pub sub: String,
    #[serde(default)]
    pub name: String,
    pub org: String,
    pub scope: String,
    /// The connection it belongs to.
    pub gid: String,
    pub client_id: String,
    /// The AI app's name.
    #[serde(default)]
    pub client: String,
    pub iat: u64,
    pub exp: u64,
    pub jti: String,
}

impl Claims {
    pub fn writes(&self) -> bool {
        self.scope.split(' ').any(|s| s == SCOPE_WRITE)
    }
}

/// Signs access tokens: only the MCP portal has one.
pub struct Signer {
    kid: String,
    public: String,
    key: EncodingKey,
}

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signer")
            .field("kid", &self.kid)
            .finish_non_exhaustive()
    }
}

/// PKCS#8 of an Ed25519 private key, up to its 32 secret bytes.
const ED25519_PKCS8: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];

impl Signer {
    /// The key of 32 secret random bytes.
    pub fn from_seed(seed: &[u8; 32]) -> Result<Self, String> {
        use jsonwebtoken::jwk::{AlgorithmParameters, Jwk};
        let mut der = ED25519_PKCS8.to_vec();
        der.extend_from_slice(seed);
        let key = EncodingKey::from_ed_der(&der);
        let jwk = Jwk::from_encoding_key(&key, Algorithm::EdDSA).map_err(|e| e.to_string())?;
        let AlgorithmParameters::OctetKeyPair(p) = jwk.algorithm else {
            return Err("not an Ed25519 key".into());
        };
        Ok(Self {
            kid: hash(&p.x)[..16].to_owned(),
            public: p.x,
            key,
        })
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// `{ id, x }`: what the other portals need to check its tokens.
    pub fn public_key(&self) -> Value {
        json!({ "id": self.kid, "x": self.public })
    }

    pub fn sign(&self, claims: &Claims) -> Result<String, String> {
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        header.typ = Some("at+jwt".into());
        jsonwebtoken::encode(&header, claims, &self.key).map_err(|e| e.to_string())
    }
}

// What this portal knows

pub(crate) async fn ensure_indexes(db: &Database) -> Result<(), Error> {
    db.collection::<Document>(GRANTS)
        .create_indexes([
            IndexModel::builder().keys(doc! { "hash": 1 }).build(),
            IndexModel::builder()
                .keys(doc! { "org": 1, "email": 1 })
                .build(),
            // An expired connection is forgotten a day later.
            IndexModel::builder()
                .keys(doc! { "expiresAt": 1 })
                .options(
                    IndexOptions::builder()
                        .expire_after(Duration::from_secs(86_400))
                        .build(),
                )
                .build(),
        ])
        .await
        .map(|_| ())
}

/// The organization's MCP settings.
pub async fn settings(db: &Database, org: &str) -> Result<OrgSettings, Error> {
    Ok(db
        .collection::<Document>(SETTINGS)
        .find_one(doc! { "_id": org })
        .await?
        .map(|d| settings_of(&d))
        .unwrap_or_default())
}

/// Settings from their stored document. One that cannot be read counts as off, never as the open default.
fn settings_of(d: &Document) -> OrgSettings {
    let mut d = d.clone();
    d.remove("_id");
    mongodb::bson::from_document(d).unwrap_or(OrgSettings {
        enabled: false,
        ..OrgSettings::default()
    })
}

fn grant_of(d: &Document) -> Option<Grant> {
    let text = |k: &str| d.get_str(k).map(str::to_owned).ok();
    Some(Grant {
        id: text("_id")?,
        org: text("org")?,
        email: text("email")?,
        name: text("name").unwrap_or_default(),
        client: text("client").unwrap_or_default(),
        portals: d
            .get_array("portals")
            .ok()?
            .iter()
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect(),
        write: d.get_bool("write").ok()?,
        hash: text("hash"),
        expires_at: d.get_datetime("expiresAt").ok()?.timestamp_millis(),
        revoked: d.get_bool("revoked").unwrap_or(true),
        version: d.get_i64("version").unwrap_or(0),
    })
}

/// The connection or personal token `id`, if this portal knows it.
pub async fn grant(db: &Database, id: &str) -> Result<Option<Grant>, Error> {
    Ok(db
        .collection::<Document>(GRANTS)
        .find_one(doc! { "_id": id })
        .await?
        .as_ref()
        .and_then(grant_of))
}

/// Every connection and token that has not expired.
pub async fn grants(db: &Database) -> Result<Vec<Grant>, Error> {
    let rows: Vec<Document> = db
        .collection::<Document>(GRANTS)
        .find(doc! { "expiresAt": { "$gt": DateTime::now() } })
        .sort(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().filter_map(grant_of).collect())
}

/// Stores keys, settings and connections; an older version never replaces a newer one.
pub async fn apply(db: &Database, data: &Value) -> Result<(), String> {
    let list = |k: &str| data[k].as_array().cloned().unwrap_or_default();
    let fail = |e: Error| e.to_string();
    for s in list("settings") {
        let org = s["org"]
            .as_str()
            .ok_or("MCP settings without an organization")?;
        let parsed: OrgSettings =
            serde_json::from_value(s.clone()).map_err(|e| format!("MCP settings: {e}"))?;
        let set = mongodb::bson::to_document(&parsed).map_err(|e| e.to_string())?;
        tenancy::upsert_versioned(db, SETTINGS, org, parsed.version, set)
            .await
            .map_err(fail)?;
    }
    for g in list("grants") {
        let g: Grant = serde_json::from_value(g).map_err(|e| format!("MCP connection: {e}"))?;
        let set = doc! {
            "org": &g.org, "email": g.email.to_lowercase(), "name": &g.name, "client": &g.client,
            "portals": &g.portals, "write": g.write, "hash": g.hash.clone().map_or(Bson::Null, Bson::String),
            "expiresAt": DateTime::from_millis(g.expires_at), "revoked": g.revoked, "version": g.version,
        };
        tenancy::upsert_versioned(db, GRANTS, &g.id, g.version, set)
            .await
            .map_err(fail)?;
    }
    // Last: without its key no token works, so whatever was turned off is known by then.
    let mut keys = Vec::new();
    for k in list("keys") {
        let (Some(id), Some(x)) = (k["id"].as_str(), k["x"].as_str()) else {
            return Err("MCP key without its id".into());
        };
        DecodingKey::from_ed_components(x).map_err(|e| format!("MCP key: {e}"))?;
        db.collection::<Document>(KEYS)
            .update_one(
                doc! { "_id": id },
                doc! { "$set": { "x": x }, "$setOnInsert": { "at": DateTime::now() } },
            )
            .upsert(true)
            .await
            .map_err(fail)?;
        keys.push(id.to_owned());
    }
    // A list of keys is the whole list: one the MCP portal no longer uses opens nothing any more.
    if !keys.is_empty() {
        db.collection::<Document>(KEYS)
            .delete_many(doc! { "_id": { "$nin": keys } })
            .await
            .map_err(fail)?;
    }
    Ok(())
}

/// For the MCP portal: takes a change in and tells every portal.
pub async fn publish(records: &Records, data: Value) -> Result<(), String> {
    apply(&records.db, &data).await?;
    tell(records, EVENT, "", data).await
}

/// Queues an event of this portal (nothing when events are off).
async fn tell(records: &Records, kind: &str, org: &str, data: Value) -> Result<(), String> {
    if !records.events {
        return Ok(());
    }
    let ev = Envelope::new(kind, &records.def.id, org, "", 0, data);
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await
        .map_err(|e| e.to_string())?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Tells the MCP portal which tools this portal has.
pub(crate) async fn tell_tools(records: &Records) -> Result<(), String> {
    let tools = crate::mcp::catalogue(records)?;
    let kind = format!("{}.mcp-tools.snapshot", records.def.id);
    tell(
        records,
        &kind,
        "",
        json!({ "portal": records.def.id, "name": records.def.name, "tools": tools }),
    )
    .await
}

pub(crate) fn bindings(records: &Records) -> Vec<String> {
    if records.def.id == "mcp" {
        return Vec::new();
    }
    vec![EVENT.to_owned(), TOOLS_REQUEST.to_owned()]
}

pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    // `events::check_sender` made sure that only the MCP portal sends these.
    if ev.source != "mcp" || records.def.id == "mcp" {
        return Ok(());
    }
    match ev.kind.as_str() {
        EVENT => apply(&records.db, &ev.data).await,
        TOOLS_REQUEST => tell_tools(records).await,
        _ => Ok(()),
    }
}

// Checking a call

/// Why a token did not open the door.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denied {
    /// Unknown, expired, revoked or made for somewhere else: sign in again (401).
    Invalid(&'static str),
    /// The token is fine, but the person may not use MCP here now (403).
    Refused(String),
    /// Something broke on our side (503).
    Failed,
}

impl From<Error> for Denied {
    fn from(e: Error) -> Self {
        tracing::error!(error = %e, "checking an MCP token failed");
        Self::Failed
    }
}

/// The person behind a bearer token of this portal's `/mcp`: a personal access token or a signed access token.
pub async fn authenticate(state: &AppState, token: &str) -> Result<Person, Denied> {
    let db = &state.records.db;
    let portal = &state.records.def.id;
    let now = DateTime::now().timestamp_millis();
    let grant = if token.starts_with(TOKEN_PREFIX) {
        db.collection::<Document>(GRANTS)
            .find_one(doc! { "hash": hash(token) })
            .await?
            .as_ref()
            .and_then(grant_of)
            .ok_or(Denied::Invalid("This personal access token is not known."))?
    } else {
        let claims = verify(state, token).await?;
        // A new connection may be used before this portal heard of it; a revoked one is always known.
        let known = grant(db, &claims.gid).await?;
        if known
            .as_ref()
            .is_some_and(|g| g.revoked || g.email != claims.sub || g.org != claims.org)
        {
            return Err(Denied::Invalid("This connection was removed."));
        }
        let write = claims.writes();
        Grant {
            write: write && known.is_none_or(|g| g.write),
            id: claims.gid,
            org: claims.org,
            email: claims.sub,
            name: claims.name,
            client: claims.client,
            portals: vec![portal.clone()],
            hash: None,
            expires_at: now + 1,
            revoked: false,
            version: 0,
        }
    };
    if grant.revoked {
        return Err(Denied::Invalid("This personal access token was revoked."));
    }
    if grant.expires_at <= now {
        return Err(Denied::Invalid("This personal access token has expired."));
    }
    if !grant.portals.iter().any(|p| p == portal) {
        return Err(Denied::Refused(format!(
            "This personal access token is not for {}.",
            state.records.def.name
        )));
    }
    person(state, &grant).await
}

/// Looks the grant's person up in this portal: their role now and the organization's MCP settings.
pub async fn person(state: &AppState, grant: &Grant) -> Result<Person, Denied> {
    let db = &state.records.db;
    let portal = &state.records.def.id;
    let email = grant.email.to_lowercase();
    let user = plain_user(&state.auth, &email, &grant.name);
    let access = tenancy::access(db, &user, portal, &grant.org, &catalog().ids())
        .await?
        .ok_or_else(|| {
            Denied::Refused(format!(
                "{email} has no access to {} in this organization.",
                state.records.def.name
            ))
        })?;
    let settings = settings(db, &grant.org).await?;
    if let Some(why) = settings.problem(portal, &access, user.admin) {
        return Err(Denied::Refused(why));
    }
    let limits = crate::access::of(&state.records, &user, &access.slug).await?;
    let limits = limits.unwrap_or_default();
    Ok(Person {
        user,
        access,
        write: grant.write && !settings.read_only && !limits.read_only,
        limits,
        read_only: settings.read_only,
        blocked: settings.blocks(portal),
        per_hour: settings.per_hour,
        connection: grant.id.clone(),
        client: grant.client.clone(),
    })
}

/// Checks a signed access token: our key, our issuer, this portal as its audience, not expired.
async fn verify(state: &AppState, token: &str) -> Result<Claims, Denied> {
    const BAD: Denied = Denied::Invalid("The access token is not valid or has expired.");
    let Some(kid) = decode_header(token)
        .ok()
        .filter(|h| h.alg == Algorithm::EdDSA)
        .and_then(|h| h.kid)
    else {
        return Err(BAD);
    };
    let Some(row) = state
        .records
        .db
        .collection::<Document>(KEYS)
        .find_one(doc! { "_id": kid })
        .await?
    else {
        return Err(BAD);
    };
    let key = row
        .get_str("x")
        .ok()
        .and_then(|x| DecodingKey::from_ed_components(x).ok())
        .ok_or(BAD)?;
    let mut rules = Validation::new(Algorithm::EdDSA);
    rules.set_issuer(&[issuer(&state.cfg)]);
    rules.set_audience(&[resource(&state.cfg, &state.records.def.id)]);
    rules.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    rules.leeway = 10;
    decode::<Claims>(token, &key, &rules)
        .map(|t| t.claims)
        .map_err(|_| BAD)
}

// HTTP: discovery and the door of /mcp

/// `/.well-known/oauth-protected-resource` (RFC 9728): where to sign in for this portal's `/mcp`.
fn metadata(state: &AppState) -> Value {
    json!({
        "resource": resource(&state.cfg, &state.records.def.id),
        "resource_name": format!("DashApp {}", state.records.def.name),
        "authorization_servers": [issuer(&state.cfg)],
        "scopes_supported": [SCOPE_READ, SCOPE_WRITE],
        "bearer_methods_supported": ["header"],
        "resource_documentation": format!("{}/", issuer(&state.cfg)),
    })
}

pub(crate) fn routes() -> axum::Router<AppState> {
    use axum::extract::State;
    use axum::http::{StatusCode, header};
    use axum::routing::get;
    let describe = get(|State(s): State<AppState>| async move {
        (
            [
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
                (header::CACHE_CONTROL, "public, max-age=3600"),
            ],
            axum::Json(metadata(&s)),
        )
    });
    axum::Router::new()
        .route("/.well-known/oauth-protected-resource", describe.clone())
        .route("/.well-known/oauth-protected-resource/mcp", describe)
        // Clients look for more names than these: say no, instead of answering with the web app.
        .route(
            "/.well-known/{*rest}",
            get(|| async {
                (
                    StatusCode::NOT_FOUND,
                    axum::Json(json!({ "error": "Not found." })),
                )
            }),
        )
}

/// Lets a call into `/mcp` with the operator's token, a personal access token or a signed access token, and puts the
/// [`Caller`] on the request. Everything else is told where to sign in.
pub(crate) async fn gate(
    axum::extract::State(state): axum::extract::State<AppState>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    let challenge = |error: Option<&str>| {
        let more = error.map_or(String::new(), |e| {
            format!(", error=\"invalid_token\", error_description=\"{e}\"")
        });
        let value = format!(
            "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{SCOPE_READ} {SCOPE_WRITE}\"{more}",
            state.cfg.app_url(&state.records.def.id)
        );
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, value)],
            error.unwrap_or("unauthorized").to_owned(),
        )
            .into_response()
    };
    let authorization = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let operator = state
        .cfg
        .mcp_token
        .as_deref()
        .is_some_and(|t| crate::token_matches(t, authorization));
    let caller = if operator {
        Caller::Operator
    } else {
        let Some(token) = crate::auth::bearer(req.headers()) else {
            return challenge(None);
        };
        match authenticate(&state, token).await {
            Ok(p) => Caller::Person(p.into()),
            Err(Denied::Invalid(why)) => return challenge(Some(why)),
            Err(Denied::Refused(why)) => {
                return (StatusCode::FORBIDDEN, axum::Json(json!({ "error": why })))
                    .into_response();
            }
            Err(Denied::Failed) => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    axum::Json(json!({ "error": "Try again in a moment." })),
                )
                    .into_response();
            }
        }
    };
    let admin = match &caller {
        Caller::Operator => true,
        Caller::Person(p) => p.user.admin,
    };
    if let Some(closed) = crate::modes::refusal(&state.records, admin) {
        return closed;
    }
    req.extensions_mut().insert(caller);
    next.run(req).await
}

// The log of calls

/// One tool call, for the MCP portal's log: never its arguments or its answer.
pub(crate) struct CallNote<'a> {
    pub org: &'a str,
    pub caller: &'a Caller,
    pub tool: &'a str,
    /// read, write or confirm (hard to undo).
    pub kind: &'a str,
    pub module: Option<&'a str>,
    pub reason: Option<&'a str>,
    pub error: Option<String>,
    pub took: Duration,
    /// How many characters the arguments and the answer have: what the call costs the AI app.
    pub asked: usize,
    pub answered: usize,
}

pub(crate) async fn note(records: &Records, call: CallNote<'_>) {
    if !records.events {
        return;
    }
    let portal = &records.def.id;
    let (email, client, connection) = match call.caller {
        Caller::Operator => (format!("mcp@{portal}"), "DashApp operator".to_owned(), None),
        Caller::Person(p) => (
            p.user.email.clone(),
            p.client.clone(),
            Some(p.connection.clone()),
        ),
    };
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let ev = Envelope::new(
        &format!("{portal}.mcp-calls.created"),
        portal,
        call.org,
        &email,
        0,
        json!({ "id": uuid::Uuid::new_v4().simple().to_string(), "title": cut(call.tool, 64), "changed": [], "source": null,
            "values": {
                "tool": cut(call.tool, 64), "kind": call.kind, "module": call.module.map(|m| cut(m, 40)),
                "reason": call.reason.map(|r| cut(r.trim(), 500)), "ok": call.error.is_none(),
                "error": call.error.map(|e| cut(&e, 300)),
                "ms": u64::try_from(call.took.as_millis()).unwrap_or(u64::MAX),
                "askedChars": call.asked, "answerChars": call.answered,
                "client": client, "connection": connection, "operator": matches!(call.caller, Caller::Operator),
            } }),
    );
    match records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await
    {
        Ok(_) => records.outbox_ready.notify_one(),
        Err(e) => tracing::error!(error = %e, tool = call.tool, "noting an MCP call failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(role: &str) -> OrgAccess {
        OrgAccess {
            slug: "acme".into(),
            name: "Acme".into(),
            logo: None,
            role: role.into(),
            portals: vec!["crm".into()],
        }
    }

    #[test]
    fn settings_say_who_may_connect_and_where() {
        let s = OrgSettings::default();
        assert_eq!(s.problem("crm", &access("owner"), false), None);
        assert_eq!(s.problem("crm", &access("admin"), false), None);
        assert!(
            s.problem("crm", &access("member"), false)
                .unwrap()
                .contains("Only owners and admins of Acme")
        );
        assert_eq!(s.problem("crm", &access("member"), true), None);
        let open = OrgSettings {
            who: Who::Everyone,
            portals: Some(vec!["hr".into()]),
            ..OrgSettings::default()
        };
        assert_eq!(open.problem("hr", &access("member"), false), None);
        assert_eq!(
            open.problem("crm", &access("owner"), false).unwrap(),
            "Acme does not allow AI apps in CRM."
        );
        let off = OrgSettings {
            enabled: false,
            ..open
        };
        assert!(
            off.problem("hr", &access("owner"), false)
                .unwrap()
                .contains("turned AI apps (MCP) off")
        );
    }

    /// Settings that cannot be read must not open what an organization closed.
    #[test]
    fn unreadable_settings_count_as_off() {
        assert!(!settings_of(&doc! { "_id": "acme", "enabled": "maybe" }).enabled);
        let s = settings_of(&doc! { "_id": "acme", "readOnly": true, "version": 3_i64 });
        assert_eq!(
            OrgSettings {
                blocked_tools: ["crm.refund", "*.delete_record", "hr.run_payroll"]
                    .map(String::from)
                    .to_vec(),
                ..OrgSettings::default()
            }
            .blocks("crm"),
            ["refund", "delete_record"]
        );
        assert!(s.enabled && s.read_only && s.version == 3 && s.per_hour == 1000);
    }

    #[test]
    fn a_key_has_one_id_and_its_public_half() {
        let a = Signer::from_seed(&[7; 32]).unwrap();
        let b = Signer::from_seed(&[7; 32]).unwrap();
        assert_eq!(a.kid(), b.kid());
        assert_eq!(a.kid().len(), 16);
        assert_ne!(a.kid(), Signer::from_seed(&[8; 32]).unwrap().kid());
        let x = a.public_key()["x"].as_str().unwrap().to_owned();
        assert!(DecodingKey::from_ed_components(&x).is_ok());
        assert!(!format!("{a:?}").contains(&x));
        assert_eq!(hash("a").len(), 64);
    }
}
