//! Signing a computer in (DEVICE_API.md, "Sign-in"): the app asks for a short code, its person allows it in the browser
//! where they are signed in to DashApp, and the app exchanges the code, with PKCE, for a token of its own. Only the
//! token's hash is stored. Every call of the app is checked again here: device, organization, membership, access.

use crate::people::{self, Grant, Viewer};
use crate::refusal::{Answer, Refusal, invalid, refuse};
use crate::store::{DAY, DEVICES, MINUTE, PAIRS, coll, insert_once, int, now, opt_int, text};
use crate::{releases, settings};
use axum::http::HeaderMap;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::auth::{User, bearer};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::tenancy::{self, MEMBERS, ORGS};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// How long a code can be allowed and exchanged.
const CODE_MS: i64 = 10 * MINUTE;
const POLL_SECONDS: i64 = 3;
const TRIES: i64 = 5;
/// A token nobody uses for this long has to sign in again.
const IDLE_MS: i64 = 90 * DAY;
/// Letters and digits nobody mixes up.
const ALPHABET: &[u8; 28] = b"BCDFGHJKLMNPQRSTVWXZ23456789";

const PAIR_LIMIT: Limit = Limit::per_minute(30, 3000);
const CODE_LIMIT: Limit = Limit::per_minute(30, 30);
const POLL_LIMIT: Limit = Limit::per_minute(600, 60);
pub const CALL_LIMIT: Limit = Limit::per_minute(u32::MAX, 120);
pub const PART_LIMIT: Limit = Limit::per_minute(u32::MAX, 300);

/// What the app knows about its computer.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Facts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_cores: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
}

impl Facts {
    /// The facts to store. A computer that signs in has to say its name, platform and version.
    pub fn checked(&self, first: bool) -> Answer<Document> {
        let d = match crate::store::bson(self)? {
            Bson::Document(d) => d,
            _ => Document::new(),
        };
        for (k, v) in &d {
            let shown = v.as_str().is_none_or(|t| {
                !t.trim().is_empty() && t.chars().count() <= 200 && !t.chars().any(char::is_control)
            });
            if !shown {
                return Err(invalid(&format!("device.{k}"), "Use 1 to 200 characters."));
            }
        }
        if self
            .platform
            .as_deref()
            .is_some_and(|p| !releases::PLATFORMS.contains(&p))
        {
            return Err(invalid(
                "device.platform",
                "Use win32, darwin, linux, android or ios.",
            ));
        }
        let missing = ["name", "platform", "appVersion"]
            .into_iter()
            .find(|k| first && !d.contains_key(k));
        match missing {
            Some(k) => Err(invalid(&format!("device.{k}"), "This is required.")),
            None => Ok(d),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairInput {
    code_challenge: String,
    code_challenge_method: String,
    #[serde(default)]
    login: Option<String>,
    device: Facts,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TokenInput {
    pair_id: String,
    code_verifier: String,
}

fn new_code() -> String {
    let picks = Sha256::digest(token(16).as_bytes());
    let mut code: String = picks
        .iter()
        .take(8)
        .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
        .collect();
    code.insert(4, '-');
    code
}

/// A code as a person types it: any case, with or without the dash.
fn tidy_code(typed: &str) -> String {
    let mut code: String = typed
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect::<String>()
        .to_uppercase();
    if code.len() == 8 {
        code.insert(4, '-');
    }
    code
}

fn encoded(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The page that signs the person in and then asks them: the organization's own login page when its link is known.
fn verify_url(superadmin: &str, origin: &str, login: Option<&str>, code: &str) -> String {
    let back = format!(
        "/sso?return={}",
        encoded(&format!("{origin}/connect?code={code}"))
    );
    match login.map(str::trim).filter(|l| settings::is_link(l)) {
        Some(l) => format!("{superadmin}/login/{l}?next={}", encoded(&back)),
        None => format!("{superadmin}{back}"),
    }
}

fn pkce(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// `POST /api/device/pair`
pub async fn begin(s: &AppState, headers: &HeaderMap, input: PairInput) -> Answer<Value> {
    s.limiter.check(
        "tracker-pair",
        client_ip(headers).as_deref(),
        "all",
        PAIR_LIMIT,
    )?;
    let challenge = input.code_challenge.trim();
    let plain = challenge
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if input.code_challenge_method != "S256" || challenge.len() != 43 || !plain {
        return Err(invalid(
            "codeChallenge",
            "Use the S256 method and its 43 characters.",
        ));
    }
    let device = input.device.checked(true)?;
    let (platform, version) = (text(&device, "platform"), text(&device, "appVersion"));
    if releases::required(&s.records, &platform, &version).await? {
        return Err(refuse(
            426,
            "update-required",
            "This version of the app is too old. Install the newest one first.",
        ));
    }
    let (pair, expires) = (token(24), now() + CODE_MS);
    let code = loop {
        let code = new_code();
        let row = doc! {
            "_id": token_hash(&pair), "code": &code, "challenge": challenge, "device": &device, "status": "waiting", "tries": 0,
            "createdAt": now(), "expiresAt": expires, "expireAt": DateTime::from_millis(expires + MINUTE),
        };
        if insert_once(&s.records.db, PAIRS, row).await? {
            break code;
        }
    };
    let origin = &s.cfg.public_origin;
    Ok(json!({
        "pairId": pair, "userCode": code, "portalUrl": format!("{origin}/connect"),
        "verifyUrl": verify_url(&s.cfg.superadmin_url, origin, input.login.as_deref(), &code),
        "expiresAt": expires, "expiresInSeconds": CODE_MS / 1000, "pollSeconds": POLL_SECONDS,
    }))
}

fn over() -> Refusal {
    refuse(410, "expired", "This sign-in is over. Start again.")
}

/// `POST /api/device/token`
pub async fn exchange(s: &AppState, headers: &HeaderMap, input: TokenInput) -> Answer<Value> {
    let db = &s.records.db;
    let id = token_hash(&input.pair_id);
    s.limiter.check(
        "tracker-token",
        client_ip(headers).as_deref(),
        &id,
        POLL_LIMIT,
    )?;
    let pair = coll(db, PAIRS)
        .find_one(doc! { "_id": &id })
        .await?
        .filter(|p| int(p, "expiresAt") > now())
        .ok_or_else(over)?;
    if !(43..=128).contains(&input.code_verifier.len())
        || pkce(&input.code_verifier) != text(&pair, "challenge")
    {
        if int(&pair, "tries") + 1 >= TRIES {
            coll(db, PAIRS).delete_one(doc! { "_id": &id }).await?;
        } else {
            coll(db, PAIRS)
                .update_one(doc! { "_id": &id }, doc! { "$inc": { "tries": 1 } })
                .await?;
        }
        return Err(refuse(
            400,
            "bad-verifier",
            "The code verifier does not fit.",
        ));
    }
    match text(&pair, "status").as_str() {
        "waiting" => return Ok(json!({ "status": "pending", "pollSeconds": POLL_SECONDS })),
        "denied" => return Err(refuse(403, "denied", "This computer was not allowed.")),
        _ => {}
    }
    // Once, even when two calls ask at the same moment.
    let taken = coll(db, PAIRS)
        .delete_one(doc! { "_id": &id, "status": "allowed" })
        .await?;
    if taken.deleted_count == 0 {
        return Err(over());
    }
    connect(s, &pair).await
}

/// The new device of an allowed pair, with the only copy of its token.
async fn connect(s: &AppState, pair: &Document) -> Answer<Value> {
    let records = &s.records;
    let (org, email) = (text(pair, "org"), text(pair, "email"));
    let facts = pair.get_document("device").cloned().unwrap_or_default();
    let machine = text(&facts, "machineId");
    if !machine.is_empty() {
        let same =
            doc! { "org": &org, "email": &email, "machineId": machine, "revokedAt": Bson::Null };
        let set = doc! { "$set": { "revokedAt": now(), "revokedBy": "sign-in" } };
        coll(&records.db, DEVICES).update_many(same, set).await?;
    }
    let (id, secret) = (token(12), format!("dtk_{}", token(32)));
    let mut row = facts.clone();
    row.extend(doc! {
        "_id": &id, "org": &org, "email": &email, "tokenHash": token_hash(&secret), "createdAt": now(), "lastSeenAt": now(),
        "revokedAt": Bson::Null, "state": "stopped",
    });
    coll(&records.db, DEVICES).insert_one(row).await?;
    let grant = people::find(records, &org, &email)
        .await?
        .unwrap_or_default();
    let zone = people::settle_zone(records, &org, &grant, &text(&facts, "timeZone")).await?;
    Ok(json!({
        "status": "connected", "token": secret,
        "device": { "id": id, "name": text(&facts, "name") },
        "person": { "email": email, "name": grant.called(), "timeZone": zone },
        "org": org_json(records, &org).await?,
        "portalUrl": format!("{}/o/{org}", s.cfg.public_origin),
    }))
}

/// The organization as the app knows it, with the link of its login page for the next sign-in.
pub async fn org_json(records: &Records, org: &str) -> ApiResult<Value> {
    let (s, _) = settings::read(records, org).await?;
    Ok(
        json!({ "slug": org, "name": tenancy::org_name(&records.db, org).await?, "login": s.login_link }),
    )
}

// ── In the browser ───────────────────────────────────────────────────────────────────────────────────────────────────

/// The pair behind a code that still waits for its person.
async fn waiting(s: &AppState, user: &User, code: &str) -> ApiResult<Document> {
    s.limiter
        .check("tracker-code", None, &user.email, CODE_LIMIT)?;
    let filter =
        doc! { "code": tidy_code(code), "status": "waiting", "expiresAt": { "$gt": now() } };
    coll(&s.records.db, PAIRS)
        .find_one(filter)
        .await?
        .ok_or_else(|| {
            ApiError::not_found(
                "This code does not work (any more). Start the sign-in in the app again.",
            )
        })
}

/// Which computer asks, and where this person could use it.
pub async fn asked(s: &AppState, headers: &HeaderMap, code: &str) -> ApiResult<Value> {
    let user = s.user(headers)?;
    let pair = waiting(s, &user, code).await?;
    let mut orgs = Vec::new();
    for o in tenancy::orgs_for(&s.records.db, &user, &s.records.def.id, &catalog().ids()).await? {
        let grant = people::find(&s.records, &o.slug, &user.email.to_lowercase()).await?;
        orgs.push(json!({ "slug": o.slug, "name": o.name, "logo": o.logo, "access": grant.is_some_and(|g| g.active) }));
    }
    let d = pair.get_document("device").cloned().unwrap_or_default();
    Ok(json!({
        "code": text(&pair, "code"), "expiresAt": int(&pair, "expiresAt"), "email": user.email, "orgs": orgs,
        "device": { "name": text(&d, "name"), "platform": text(&d, "platform"), "osName": text(&d, "osName"), "appVersion": text(&d, "appVersion") },
    }))
}

/// The person's answer. A yes needs tracking access of their own in that organization.
pub async fn answer(
    s: &AppState,
    headers: &HeaderMap,
    code: &str,
    org: Option<&str>,
) -> ApiResult<Value> {
    let user = s.user(headers)?;
    let pair = waiting(s, &user, code).await?;
    let set = match org {
        None => doc! { "status": "denied" },
        Some(org) => {
            let v = Viewer::of(s, headers, org).await?;
            let member = doc! { "org": org, "email": &v.email };
            let grant = v.person(&s.records, "").await?;
            if !grant.active
                || coll(&s.records.db, MEMBERS)
                    .find_one(member)
                    .await?
                    .is_none()
            {
                return Err(ApiError::forbidden(
                    "You have no access to the Time Tracker here. Ask an owner or admin of the organization.",
                ));
            }
            doc! { "status": "allowed", "org": org, "email": &v.email }
        }
    };
    let filter = doc! { "_id": text(&pair, "_id"), "status": "waiting" };
    coll(&s.records.db, PAIRS)
        .update_one(filter, doc! { "$set": set })
        .await?;
    Ok(json!({ "status": if org.is_some() { "allowed" } else { "denied" } }))
}

// ── Every call of a signed-in app ────────────────────────────────────────────────────────────────────────────────────

/// The computer that calls and the person it belongs to.
pub struct Caller {
    pub device: Document,
    pub id: String,
    pub org: String,
    pub grant: Grant,
}

impl Caller {
    pub fn email(&self) -> &str {
        &self.grant.email
    }

    pub fn zone(&self) -> &str {
        &self.grant.zone
    }
}

pub async fn caller(s: &AppState, headers: &HeaderMap, limit: (&str, Limit)) -> Answer<Caller> {
    let db = &s.records.db;
    let signed_out = || refuse(401, "signed-out", "Sign in again.");
    let secret = bearer(headers)
        .filter(|t| t.starts_with("dtk_"))
        .ok_or_else(signed_out)?;
    let device = coll(db, DEVICES)
        .find_one(doc! { "tokenHash": token_hash(secret) })
        .await?
        .ok_or_else(signed_out)?;
    let (id, org, email) = (
        text(&device, "_id"),
        text(&device, "org"),
        text(&device, "email"),
    );
    s.limiter.check(limit.0, None, &id, limit.1)?;
    if opt_int(&device, "revokedAt").is_some() {
        return Err(refuse(
            401,
            "revoked",
            "This computer was signed out by somebody who manages your time, or by a newer sign-in.",
        ));
    }
    let seen = int(&device, "lastSeenAt");
    if now() - seen > IDLE_MS {
        return Err(signed_out());
    }
    let grant = allowed(s, &org, &email).await?;
    if now() - seen > 20_000 {
        coll(db, DEVICES)
            .update_one(
                doc! { "_id": &id },
                doc! { "$set": { "lastSeenAt": now() } },
            )
            .await?;
    }
    Ok(Caller {
        device,
        id,
        org,
        grant,
    })
}

/// May this person still track time here? Asked at every call, so an end counts at once.
async fn allowed(s: &AppState, org: &str, email: &str) -> Answer<Grant> {
    let db = &s.records.db;
    let open = coll(db, ORGS).find_one(doc! { "_id": org }).await?;
    if open.is_none_or(|o| o.get_str("status").unwrap_or("active") != "active") {
        return Err(refuse(401, "org-closed", "This organization is closed."));
    }
    if coll(db, MEMBERS)
        .find_one(doc! { "org": org, "email": email })
        .await?
        .is_none()
    {
        return Err(refuse(
            401,
            "not-member",
            "You are no longer a member of this organization.",
        ));
    }
    let user = User {
        email: email.to_owned(),
        name: String::new(),
        admin: false,
    };
    let access = tenancy::access(db, &user, &s.records.def.id, org, &catalog().ids()).await?;
    let grant = people::find(&s.records, org, email)
        .await?
        .filter(|g| g.active && access.is_some());
    grant.ok_or_else(|| refuse(401, "no-access", "Your access to the Time Tracker ended."))
}

/// `POST /api/device/sign-out`
pub async fn sign_out(records: &Records, c: &Caller) -> Answer<()> {
    people::end_sessions(
        records,
        doc! { "org": &c.org, "email": c.email(), "device": &c.id },
        "stopped",
        now(),
    )
    .await?;
    let set = doc! { "$set": { "revokedAt": now(), "revokedBy": c.email(), "state": "stopped" }, "$unset": { "tokenHash": "" } };
    coll(&records.db, DEVICES)
        .update_one(doc! { "_id": &c.id }, set)
        .await?;
    Ok(())
}

/// Signs a computer out from the portal: its next call is refused.
pub async fn revoke(records: &Records, v: &Viewer, id: &str) -> ApiResult<()> {
    let missing = || ApiError::not_found("This device is not signed in (any more).");
    let filter = doc! { "_id": id, "org": &v.org, "revokedAt": Bson::Null };
    let device = coll(&records.db, DEVICES)
        .find_one(filter.clone())
        .await?
        .ok_or_else(missing)?;
    let email = text(&device, "email");
    if !v.sees(&email) {
        return Err(missing());
    }
    let set = doc! { "$set": { "revokedAt": now(), "revokedBy": &v.email, "state": "stopped" } };
    coll(&records.db, DEVICES).update_one(filter, set).await?;
    people::end_sessions(
        records,
        doc! { "org": &v.org, "email": email, "device": id },
        "access",
        now(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_easy_to_type() {
        let code = new_code();
        assert_eq!((code.len(), code.as_bytes()[4]), (9, b'-'));
        assert!(code.bytes().all(|b| b == b'-' || ALPHABET.contains(&b)));
        assert_eq!(tidy_code(" bcdf 2345"), "BCDF-2345");
        assert_eq!(tidy_code("bcd"), "BCD");
    }

    #[test]
    fn the_browser_goes_to_the_organizations_login_page_and_back() {
        let of = |login| {
            verify_url(
                "https://app.x.test",
                "https://tracker.x.test",
                login,
                "BCDF-2345",
            )
        };
        let back = "%2Fsso%3Freturn%3Dhttps%253A%252F%252Ftracker.x.test%252Fconnect%253Fcode%253DBCDF-2345";
        assert_eq!(
            of(Some("acme")),
            format!("https://app.x.test/login/acme?next={back}")
        );
        let standard = "https://app.x.test/sso?return=https%3A%2F%2Ftracker.x.test%2Fconnect%3Fcode%3DBCDF-2345";
        for odd in [None, Some(""), Some("../evil"), Some("a?b"), Some("UP")] {
            assert_eq!(of(odd), standard, "{odd:?}");
        }
    }

    #[test]
    fn pkce_is_the_one_of_rfc_7636() {
        assert_eq!(
            pkce("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn a_computer_says_what_it_is() {
        let facts = Facts {
            name: Some("DESK".into()),
            platform: Some("linux".into()),
            app_version: Some("1.0.0".into()),
            ..Facts::default()
        };
        assert_eq!(facts.checked(true).unwrap().len(), 3);
        assert!(
            Facts {
                name: Some(" ".into()),
                ..facts.clone()
            }
            .checked(false)
            .is_err()
        );
        for phone in ["android", "ios"] {
            let f = Facts {
                platform: Some(phone.into()),
                ..facts.clone()
            };
            assert!(f.checked(true).is_ok(), "{phone}");
        }
        assert!(
            Facts {
                platform: Some("beos".into()),
                ..facts.clone()
            }
            .checked(true)
            .is_err()
        );
        assert!(
            Facts {
                name: None,
                ..facts.clone()
            }
            .checked(true)
            .is_err()
        );
        assert!(
            Facts {
                name: None,
                ..facts
            }
            .checked(false)
            .is_ok()
        );
    }
}
