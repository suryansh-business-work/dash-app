//! Records of the other portals, for an app with a key. The key says per portal whether it may read, or read and change
//! (`readPortals`, `writePortals`); nothing is open until an owner or admin of the organization chose it. A call works
//! as that person (`recordsBy`) and goes to the portal's own service on the private network
//! ([`portal_engine::internal`]), which holds it to its own rules: this portal never reads another's database and never
//! decides what a record may be. When that person is no longer an owner or admin, the key's way to records is closed.

use crate::api::{Caller, Input, Refusal};
use crate::catalogue;
use crate::common::{text, words};
use axum::http::StatusCode;
use portal_engine::auth::User;
use portal_engine::catalog::catalog;
use portal_engine::config::Config;
use portal_engine::definitions::Book;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::internal::{ACTOR, SERVICE, records_token};
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::tenancy;
use reqwest::Method;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Duration;
use url::Url;

/// The fields of a key that hold its access.
pub const READS: &str = "readPortals";
pub const WRITES: &str = "writePortals";
/// Whom it works as.
pub const BY: &str = "recordsBy";
/// Where these calls sit in the key API.
const PATH: &str = "/records/";
const PATIENCE: Duration = Duration::from_secs(20);
/// The most of one list field.
const MOST: usize = 30;
const REFERENCE_MAX: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    List,
    Read,
    Create,
    Update,
}

impl Act {
    fn writes(self) -> bool {
        matches!(self, Self::Create | Self::Update)
    }
}

// ---- What a key may do ----

/// Access per portal as a form sends it: `{ "crm": "read", "hr": "write" }`. "write" reads too.
pub type Access = BTreeMap<String, String>;

/// The record values of `access`, or why it cannot be chosen.
pub fn check(book: &Book, access: &Access) -> Result<(Vec<String>, Vec<String>), String> {
    let known = catalogue::portals(book);
    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    for (portal, may) in access {
        if !known.iter().any(|p| p["id"] == *portal) {
            return Err(format!(
                "There is no portal \"{}\" to give access to.",
                crate::common::line(portal, 40)
            ));
        }
        match may.as_str() {
            "read" => reads.push(portal.clone()),
            "write" => writes.push(portal.clone()),
            _ => return Err("Choose read or write for each portal.".into()),
        }
    }
    if reads.len() > MOST || writes.len() > MOST {
        return Err(format!("Choose at most {MOST} portals of each kind."));
    }
    Ok((reads, writes))
}

/// The access a key holds, as [`Access`].
pub fn of(values: &Map<String, Value>) -> Access {
    let reads = words(values, READS).into_iter().map(|p| (p, "read".into()));
    let writes = words(values, WRITES)
        .into_iter()
        .map(|p| (p, "write".into()));
    reads.chain(writes).collect()
}

/// Is `email` an owner or admin of the organization now? Only they give access to records, and a key is worth no more
/// than the person who gave it.
pub async fn may_give(records: &Records, org: &str, email: &str) -> ApiResult<bool> {
    // As a member, never as a platform admin: the other portals know the person only as that.
    let person = User {
        email: email.to_owned(),
        name: String::new(),
        admin: false,
    };
    let me = &records.def.id;
    let found = tenancy::access(&records.db, &person, me, org, &catalog().ids()).await?;
    Ok(found.is_some_and(|a| matches!(a.role.as_str(), "owner" | "admin")))
}

/// Puts `access`, given by `email`, into the values of a key.
pub async fn give(
    records: &Records,
    org: &str,
    values: &mut Map<String, Value>,
    access: &Access,
    email: &str,
) -> ApiResult<()> {
    let wrong = |why: String| ApiError::invalid([("records".to_owned(), why)].into());
    let (reads, writes) = check(&records.definitions(), access).map_err(wrong)?;
    if !access.is_empty() && !may_give(records, org, email).await? {
        return Err(wrong(
            "A key uses records as the person who allows it, so an owner or admin of the organization must do it."
                .into(),
        ));
    }
    values.insert(READS.into(), json!(reads));
    values.insert(WRITES.into(), json!(writes));
    let by = (!access.is_empty()).then_some(email);
    values.insert(BY.into(), json!(by));
    Ok(())
}

/// May the caller do `act` with the records of `portal`?
fn check_access(caller: &Caller, act: Act, portal: &str) -> Result<(), Refusal> {
    let access = caller
        .key
        .as_ref()
        .map(|k| of(&k.values))
        .unwrap_or_default();
    match access.get(portal).map(String::as_str) {
        Some("write") => Ok(()),
        Some(_) if !act.writes() => Ok(()),
        may => Err(Refusal::new(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            format!(
                "This key may not {} the records of \"{}\". An owner or admin can allow it on the API keys page.",
                if may.is_some() { "change" } else { "use" },
                crate::common::line(portal, 40)
            ),
        )),
    }
}

// ---- The call ----

/// Where the portals' services are, and the key that opens their records (`RECORDS_KEY`). With `pattern`, `{id}` in it
/// is the portal (the tests).
#[derive(Clone, Default)]
pub struct Inside {
    pub pattern: Option<String>,
    pub key: Option<String>,
}

impl Inside {
    pub fn from_env() -> Self {
        let key = std::env::var("RECORDS_KEY").ok();
        Self {
            pattern: None,
            key: key.filter(|k| k.len() >= 24),
        }
    }

    /// The private address of a portal: Nginx lets no internal call in from outside.
    fn address(&self, cfg: &Config, portal: &str) -> String {
        if cfg.dev_user.is_some() && self.pattern.is_none() {
            return cfg.app_url(portal);
        }
        let set = std::env::var("PRIVATE_URL_PATTERN")
            .ok()
            .filter(|p| !p.trim().is_empty());
        self.pattern
            .clone()
            .or(set)
            .unwrap_or_else(|| "http://portal-{id}:8080".into())
            .replace("{id}", portal)
    }
}

fn unavailable(why: &str) -> Refusal {
    Refusal::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", why)
}

/// What a portal turned down, in the API's own form. Its own trouble is not the app's: 503.
fn turned_down(status: u16, answer: &Value) -> Refusal {
    let said = answer["error"].as_str().unwrap_or_default();
    let (code, status) = match status {
        400 => ("bad_request", StatusCode::BAD_REQUEST),
        403 => ("not_allowed", StatusCode::FORBIDDEN),
        404 => ("not_found", StatusCode::NOT_FOUND),
        409 => ("conflict", StatusCode::CONFLICT),
        422 => ("invalid", StatusCode::UNPROCESSABLE_ENTITY),
        429 => ("rate_limited", StatusCode::TOO_MANY_REQUESTS),
        _ => return unavailable("This portal cannot answer now. Try again in a minute."),
    };
    let mut r = Refusal::new(status, code, said);
    r.fields = answer.get("fields").filter(|f| f.is_object()).cloned();
    r
}

/// An id of a record, and nothing else that means something in an address.
fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

/// The body for the portal: only what the call knows.
fn body_of(caller: &Caller, act: Act, sent: &Map<String, Value>) -> Result<Value, Refusal> {
    let wrong = |field: &str, why: &str| {
        let mut r = Refusal::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "Check the highlighted fields.",
        );
        r.fields = Some(json!({ field: why }));
        r
    };
    let Some(values) = sent.get("values").filter(|v| v.is_object()) else {
        return Err(wrong(
            "values",
            "Send the values as a JSON object, field by field.",
        ));
    };
    if act == Act::Update {
        let version = sent.get("version").and_then(Value::as_i64);
        let Some(version) = version else {
            return Err(wrong("version", "Send the version you read, as a number."));
        };
        return Ok(json!({ "values": values, "version": version }));
    }
    let reference = match sent.get("reference") {
        None | Some(Value::Null) => return Ok(json!({ "values": values })),
        Some(Value::Number(n)) => n.to_string(),
        Some(r) => r.as_str().unwrap_or_default().trim().to_owned(),
    };
    if !(1..=REFERENCE_MAX).contains(&reference.chars().count()) {
        return Err(wrong("reference", "Use 1 to 200 characters."));
    }
    // Two apps may count from 1 alike; the keys of one client are one app.
    let key = caller.key.as_ref().map_or("", |k| k.id.as_str());
    let from = caller.client.as_ref().map_or(key, |c| c.id.as_str());
    let reference = token_hash(&format!("{from}|{reference}"));
    Ok(json!({ "values": values, "reference": reference }))
}

/// Makes a call of a key at the portal its path names. The organization is the key's, whatever was sent.
pub async fn run(
    state: &AppState,
    inside: &Inside,
    caller: &Caller,
    act: Act,
    input: &Input,
) -> Result<(StatusCode, Value), Refusal> {
    let (portal, module, id) = (input.part("portal"), input.part("module"), input.part("id"));
    check_access(caller, act, portal)?;
    let org = caller.org.as_str();
    let by = caller
        .key
        .as_ref()
        .map_or("", |k| text(&k.values, BY))
        .to_owned();
    if !may_give(&state.records, org, &by).await? {
        return Err(Refusal::new(
            StatusCode::FORBIDDEN,
            "not_allowed",
            "The person who gave this key access to records is no longer an owner or admin. Another one can give it again on the API keys page.",
        ));
    }
    let book = state.records.definitions();
    if catalogue::open_module(&book, portal, module).is_none() {
        return Err(ApiError::not_found("There is no module like that.").into());
    }
    let one = matches!(act, Act::Read | Act::Update);
    if one && !is_id(id) {
        return Err(ApiError::not_found("This record does not exist.").into());
    }
    let mut address = format!(
        "{}/api/internal/o/{org}/m/{module}",
        inside.address(&state.cfg, portal)
    );
    if one {
        address = format!("{address}/{id}");
    }
    let mut url = Url::parse(&address).map_err(|e| ApiError::internal(&e))?;
    if act == Act::List {
        let asked = |k: &str| ["q", "page", "pageSize", "sort", "dir"].contains(&k);
        let query = input
            .query
            .iter()
            .filter(|(k, _)| asked(k) || k.starts_with("f."));
        url.query_pairs_mut().extend_pairs(query);
    }
    let method = match act {
        Act::List | Act::Read => Method::GET,
        Act::Create => Method::POST,
        Act::Update => Method::PUT,
    };
    let Some(key) = &inside.key else {
        tracing::error!("RECORDS_KEY is not set: keys cannot use records");
        return Err(unavailable("Records are not set up for keys here yet."));
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(PATIENCE)
        .build()
        .map_err(|e| ApiError::internal(&e))?;
    let mut call = client
        .request(method, url)
        .bearer_auth(records_token(key, portal))
        .header(SERVICE, "developers")
        .header(ACTOR, by)
        .header("x-portal-request", "1");
    if act.writes() {
        call = call.json(&body_of(caller, act, &input.body)?);
    }
    let trouble = |e: reqwest::Error| {
        tracing::warn!(error = %e, portal, "a portal did not answer a call of a key");
        unavailable("This portal cannot answer now. Try again in a minute.")
    };
    let res = call.send().await.map_err(trouble)?;
    let status = res.status().as_u16();
    let bytes = res.bytes().await.map_err(trouble)?;
    let answer: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    match status {
        200 => Ok((StatusCode::OK, answer)),
        201 => Ok((StatusCode::CREATED, answer)),
        _ => {
            if status == 401 {
                tracing::error!(
                    portal,
                    "a portal does not take our token: its RECORDS_TOKEN is not made from our RECORDS_KEY"
                );
            }
            Err(turned_down(status, &answer))
        }
    }
}

// ---- The request log ----

/// Is this a call about records? Whoever opens this portal reads its logs, also people who may not open the portal the
/// record is of: such a call is logged without values.
pub fn is_call(path: &str) -> bool {
    path.starts_with(PATH)
}

/// What was asked: the page and the names of the fields, not what was searched for or sent.
pub fn asked(query: &std::collections::HashMap<String, String>, body: &[u8]) -> Value {
    let mut names: Vec<&String> = query.keys().collect();
    names.sort_unstable();
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let fields = body["values"].as_object();
    let fields: Vec<&String> = fields.into_iter().flat_map(Map::keys).collect();
    json!({ "query": names, "fields": fields })
}

/// What was answered: which records and how many, or the error.
pub fn answered(body: &Value) -> Value {
    if let Some(items) = body["items"].as_array() {
        let ids: Vec<&Value> = items.iter().map(|i| &i["id"]).collect();
        return json!({ "ids": ids, "total": body["total"] });
    }
    match body.get("error") {
        Some(_) => body.clone(),
        None => json!({ "id": body["id"], "version": body["version"] }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portals_own_trouble_is_not_the_apps() {
        for (status, code) in [
            (400, "bad_request"),
            (401, "unavailable"),
            (403, "not_allowed"),
            (404, "not_found"),
            (409, "conflict"),
            (422, "invalid"),
            (429, "rate_limited"),
            (500, "unavailable"),
        ] {
            let r = turned_down(status, &json!({ "error": "x", "fields": { "a": "b" } }));
            assert_eq!(r.code, code, "{status}");
            assert!(catalogue::ERRORS.iter().any(|(_, c, _)| *c == code));
        }
    }

    #[test]
    fn an_id_is_no_way_to_another_address() {
        for bad in ["", ".", "..", "a/b", "a?b", "a%2e", &"x".repeat(65)] {
            assert!(!is_id(bad), "{bad}");
        }
        assert!(is_id("4f1c-a_9"));
    }

    #[test]
    fn a_log_names_fields_and_records_but_holds_no_value() {
        let query = [("q".to_owned(), "asha".to_owned())].into();
        let sent = br#"{ "values": { "name": "Asha Rao" }, "reference": "7" }"#;
        assert_eq!(
            asked(&query, sent),
            json!({ "query": ["q"], "fields": ["name"] })
        );
        let one = json!({ "id": "1", "version": 2, "values": { "name": "Asha Rao" } });
        assert_eq!(answered(&one), json!({ "id": "1", "version": 2 }));
        let all = json!({ "items": [one], "total": 1 });
        assert_eq!(answered(&all), json!({ "ids": ["1"], "total": 1 }));
        let error = json!({ "error": "No.", "code": "not_found" });
        assert_eq!(answered(&error), error);
    }

    #[test]
    fn the_private_address_is_never_the_public_one() {
        let mut cfg = Config::for_tests("developers", "mongodb://x", "t");
        let inside = Inside::default();
        assert_eq!(inside.address(&cfg, "crm"), cfg.app_url("crm"));
        cfg.dev_user = None;
        assert_eq!(inside.address(&cfg, "crm"), "http://portal-crm:8080");
        let set = Inside {
            pattern: Some("http://x/{id}".into()),
            key: None,
        };
        assert_eq!(set.address(&cfg, "crm"), "http://x/crm");
    }
}
