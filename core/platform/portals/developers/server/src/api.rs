//! The key API, `/api/v1/…`: one door for every call. It finds the endpoint in the catalogue (so the docs and the
//! router are the same list), checks the key, its client, the limits and the scope, runs it and writes the request
//! log. Every answer carries an `x-correlation-id`, every error the same form `{ error, code, correlationId }`.

use crate::catalogue::{self, BASE, ENDPOINTS, Endpoint, Route, Run};
use crate::common::{
    CLIENTS, HASHES, INCOMING, KEYS, active_org, line, live, now, stamp, text, today, whole, words,
};
use crate::hooks::{self, Change};
use crate::logs::{self, Call};
use crate::net::Net;
use crate::{Developers, deliveries, keys, mask, records, stats};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiError;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, ListQuery, RecordView, Records};
use portal_engine::seal;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Calls a minute from one address, and for one organization, whatever their keys allow.
const CALLS: Limit = Limit::per_minute(600, 6000);
/// Calls a minute of a key without a client, or of a client without a limit of its own.
pub const PER_MINUTE: i64 = 60;
const CORRELATION: HeaderName = HeaderName::from_static("x-correlation-id");

pub fn router(ext: Arc<Developers>) -> Router<AppState> {
    let at = |ext: Arc<Developers>| {
        move |State(state): State<AppState>,
              rest: Option<Path<String>>,
              method: Method,
              headers: HeaderMap,
              Query(query): Query<HashMap<String, String>>,
              body: Bytes| async move {
            let path = rest.map_or_else(String::new, |Path(p)| format!("/{p}"));
            let asked = Asked {
                method,
                path,
                headers,
                query,
                body,
            };
            answer(&state, &ext, asked).await
        }
    };
    Router::new()
        .route("/v1", any(at(ext.clone())))
        .route("/v1/", any(at(ext.clone())))
        .route("/v1/{*rest}", any(at(ext)))
}

struct Asked {
    method: Method,
    path: String,
    headers: HeaderMap,
    query: HashMap<String, String>,
    body: Bytes,
}

/// Why a call is turned down: the status, the code the docs list and the sentence.
#[derive(Debug)]
pub struct Refusal {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub fields: Option<Value>,
}

impl Refusal {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            fields: None,
        }
    }

    fn body(&self, correlation: &str) -> Value {
        let mut v =
            json!({ "error": self.message, "code": self.code, "correlationId": correlation });
        if let Some(f) = &self.fields {
            v["fields"] = f.clone();
        }
        v
    }
}

impl From<ApiError> for Refusal {
    fn from(e: ApiError) -> Self {
        let code = match e.status.as_u16() {
            400 => "bad_request",
            403 => "insufficient_scope",
            404 => "not_found",
            409 => "conflict",
            422 => "invalid",
            429 => "rate_limited",
            _ => "internal",
        };
        let fields = e.extra.filter(|(k, _)| *k == "fields").map(|(_, v)| v);
        Self {
            fields,
            ..Self::new(e.status, code, e.message)
        }
    }
}

impl From<mongodb::error::Error> for Refusal {
    fn from(e: mongodb::error::Error) -> Self {
        ApiError::from(e).into()
    }
}

/// Who calls: a key with its client, or the portal itself for a signed-in person's test.
#[derive(Default)]
pub struct Caller {
    pub org: String,
    pub org_name: String,
    pub key: Option<RecordView>,
    pub client: Option<RecordView>,
    /// The person behind a test.
    pub person: Option<String>,
}

impl Caller {
    /// What the caller may do: the key's scopes, narrowed to the client's when it has any.
    pub fn scopes(&self) -> Vec<String> {
        let mut own = self
            .key
            .as_ref()
            .map(|k| words(&k.values, "scopes"))
            .unwrap_or_default();
        let client = self.client.as_ref().map(|c| words(&c.values, "scopes"));
        if let Some(most) = client.filter(|c| !c.is_empty()) {
            own.retain(|s| most.contains(s));
        }
        own
    }

    /// Access to records is per portal: `records::run` checks it.
    fn may(&self, e: &Endpoint) -> bool {
        self.person.is_some()
            || matches!(e.run, Run::Records(_))
            || e.scope.is_none_or(|s| self.scopes().iter().any(|o| o == s))
    }

    fn actor(&self) -> Actor {
        let key = self.key.as_ref().map(|k| text(&k.values, "keyPrefix"));
        Actor::person(
            &self
                .person
                .clone()
                .unwrap_or_else(|| format!("api-key:{}", key.unwrap_or_default())),
        )
    }
}

/// What a call brings: the varying parts of its path, its query and its body.
#[derive(Default)]
pub struct Input {
    pub path: Vec<(String, String)>,
    pub query: HashMap<String, String>,
    pub body: Map<String, Value>,
}

impl Input {
    pub fn part(&self, name: &str) -> &str {
        let found = self.path.iter().find(|(n, _)| n == name);
        found.map_or("", |(_, v)| v.as_str())
    }

    fn asked(&self, name: &str) -> &str {
        self.query.get(name).map_or("", |v| v.trim())
    }
}

async fn answer(state: &AppState, ext: &Developers, asked: Asked) -> Response {
    let started = Instant::now();
    let correlation = seal::token(12);
    let mut caller = Caller::default();
    let done = handle(state, ext, &asked, &correlation, &mut caller).await;
    let (status, body, refusal) = match done {
        Ok((status, body)) => (status, body, None),
        Err(r) => (r.status, r.body(&correlation), Some(r)),
    };
    if let Some(key) = &caller.key {
        let refused = refusal.as_ref().is_some_and(|r| {
            [
                "invalid_key",
                "client_blocked",
                "insufficient_scope",
                "rate_limited",
            ]
            .contains(&r.code)
        });
        #[allow(clippy::cast_precision_loss)]
        let ms = (started.elapsed().as_secs_f64() * 10_000.0).round() / 10.0;
        let call = Call {
            org: &caller.org,
            method: asked.method.as_str(),
            path: &format!("{BASE}{}", asked.path),
            status: status.as_u16(),
            outcome: if refused {
                "refused"
            } else {
                stats::outcome(status.as_u16())
            },
            ms,
            key: &key.id,
            prefix: text(&key.values, "keyPrefix"),
            client: caller.client.as_ref().map_or("", |c| c.id.as_str()),
            ip: client_ip(&asked.headers).unwrap_or_default(),
            agent: header(&asked.headers, "user-agent").to_owned(),
            error: refusal.as_ref().map_or("", |r| r.message.as_str()),
            correlation: &correlation,
            request: shown(&asked),
            response: match records::is_call(&asked.path) {
                true => mask::body(&records::answered(&body)),
                false => mask::body(&body),
            },
        };
        logs::request(&state.records, &call).await;
    }
    let mut res = (status, axum::Json(body)).into_response();
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&correlation) {
        h.insert(CORRELATION, v);
    }
    h.insert(
        "access-control-expose-headers",
        HeaderValue::from_static("x-correlation-id, retry-after"),
    );
    if status == StatusCode::TOO_MANY_REQUESTS {
        h.insert("retry-after", HeaderValue::from_static("60"));
    }
    res
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

/// What the log keeps of a request: its query and body, masked.
fn shown(asked: &Asked) -> String {
    if records::is_call(&asked.path) {
        return mask::body(&records::asked(&asked.query, &asked.body));
    }
    let mut v = Map::new();
    if !asked.query.is_empty() {
        v.insert("query".into(), json!(asked.query));
    }
    if !asked.body.is_empty() {
        let raw = String::from_utf8_lossy(&asked.body);
        let read = serde_json::from_str(&raw).unwrap_or_else(|_| json!(raw));
        v.insert("body".into(), read);
    }
    if v.is_empty() {
        return String::new();
    }
    mask::body(&Value::Object(v))
}

async fn handle(
    state: &AppState,
    ext: &Developers,
    asked: &Asked,
    correlation: &str,
    caller: &mut Caller,
) -> Result<(StatusCode, Value), Refusal> {
    let found = match catalogue::route(asked.method.as_str(), &asked.path) {
        Route::To(i, path) => Ok((&ENDPOINTS[i], path)),
        Route::WrongMethod => Err(Refusal::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            format!(
                "{} does not work here. GET {BASE} lists what does.",
                asked.method
            ),
        )),
        Route::Nowhere => Err(Refusal::new(
            StatusCode::NOT_FOUND,
            "not_found",
            format!("There is nothing here. GET {BASE} lists what there is."),
        )),
    };
    if let Ok((e, _)) = &found
        && e.run == Run::Index
    {
        limit(state, &asked.headers, "-")?;
        return Ok((StatusCode::OK, catalogue::index()));
    }
    admit(state, &asked.headers, caller).await?;
    let (endpoint, path) = found?;
    if !caller.may(endpoint) {
        let scope = endpoint.scope.unwrap_or_default();
        return Err(Refusal::new(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            format!("This call needs the scope \"{scope}\"."),
        ));
    }
    let body = match asked.body.is_empty() {
        true => Map::new(),
        false => serde_json::from_slice(&asked.body).map_err(|_| {
            Refusal::new(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "Send the body as a JSON object.",
            )
        })?,
    };
    let input = Input {
        path,
        query: asked.query.clone(),
        body,
    };
    if let Run::Records(act) = endpoint.run {
        return records::run(state, &ext.inside, caller, act, &input).await;
    }
    let net = &ext.net;
    run(&state.records, net, caller, endpoint, &input, correlation).await
}

fn limit(state: &AppState, headers: &HeaderMap, org: &str) -> Result<(), Refusal> {
    let ip = client_ip(headers);
    Ok(state.limiter.check("api-v1", ip.as_deref(), org, CALLS)?)
}

/// Checks the key of a call. `caller` is filled in as far as it is known, so that a refused call is logged too.
async fn admit(state: &AppState, headers: &HeaderMap, caller: &mut Caller) -> Result<(), Refusal> {
    let invalid = |why: &str| Refusal::new(StatusCode::UNAUTHORIZED, "invalid_key", why);
    let Some(raw) = keys::from_headers(headers) else {
        limit(state, headers, "-")?;
        return Err(Refusal::new(
            StatusCode::UNAUTHORIZED,
            "missing_key",
            "Send your API key in the x-api-key header.",
        ));
    };
    let row = state
        .records
        .db
        .collection::<Document>(HASHES)
        .find_one(doc! { "_id": keys::hash(&raw) })
        .await?;
    let org = row.as_ref().and_then(|r| r.get_str("org").ok());
    // A wrong key counts against its address too, so trying keys is slow.
    limit(state, headers, org.unwrap_or("-"))?;
    let (Some(row), Some(org)) = (&row, org) else {
        return Err(invalid("This API key is not valid."));
    };
    let id = row.get_str("key").unwrap_or_default();
    let Some(key) = live(&state.records, org, KEYS, id).await? else {
        return Err(invalid("This API key is not valid."));
    };
    let Some(name) = active_org(&state.records, org).await? else {
        return Err(invalid("This organization is closed."));
    };
    caller.org = org.to_owned();
    caller.org_name = name;
    let refused = keys::refusal(&key.values, &today());
    let client_id = text(&key.values, "client").to_owned();
    caller.key = Some(key);
    if let Some(why) = refused {
        return Err(invalid(why));
    }
    if !client_id.is_empty() {
        caller.client = live(&state.records, org, CLIENTS, &client_id).await?;
        let status = caller.client.as_ref().map(|c| text(&c.values, "status"));
        if let Some(why) = keys::client_refusal(Some(status.unwrap_or("revoked"))) {
            return Err(Refusal::new(StatusCode::FORBIDDEN, "client_blocked", why));
        }
    }
    let who = caller.client.as_ref().map_or(id, |c| c.id.as_str());
    let own = caller
        .client
        .as_ref()
        .map(|c| whole(&c.values, "rateLimit"));
    let per_minute = own.filter(|n| *n > 0).unwrap_or(PER_MINUTE);
    let most = Limit {
        per_ip: 0,
        per_org: u32::try_from(per_minute).unwrap_or(u32::MAX),
        window: Duration::from_secs(60),
    };
    let scope = format!("{org}/{who}");
    if state
        .limiter
        .check("api-client", None, &scope, most)
        .is_err()
    {
        return Err(Refusal::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            format!("More than {per_minute} calls in a minute. Wait a minute and try again."),
        ));
    }
    // When the key was last used: straight onto the record, without a new version or an event per call.
    stamp(&state.records, org, KEYS, id, doc! { "lastUsedAt": now() }).await?;
    Ok(())
}

fn made(v: Value) -> (StatusCode, Value) {
    (StatusCode::CREATED, v)
}

/// Runs an endpoint for a caller who may. Also what a test from the portal runs.
pub async fn run(
    records: &Records,
    net: &Net,
    caller: &Caller,
    e: &Endpoint,
    input: &Input,
    correlation: &str,
) -> Result<(StatusCode, Value), Refusal> {
    let org = caller.org.as_str();
    let book = records.definitions();
    let actor = caller.actor();
    let id = input.part("id");
    let ok = |v: Value| (StatusCode::OK, v);
    Ok(match e.run {
        Run::Index => ok(catalogue::index()),
        Run::Whoami => ok(whoami(caller)),
        Run::Portals => ok(json!({ "items": catalogue::portals(&book) })),
        Run::Modules => {
            let portal = input.part("portal");
            let items = catalogue::modules(&book, portal)
                .ok_or_else(|| ApiError::not_found("There is no portal like that."))?;
            ok(json!({ "portal": portal, "items": items }))
        }
        Run::EventTypes => {
            let only = Some(input.asked("portal")).filter(|p| !p.is_empty());
            ok(json!({ "items": catalogue::event_types(&book, only) }))
        }
        Run::Events => {
            let limit = input.asked("limit").parse().unwrap_or(50).clamp(1, 100);
            let (after, kind) = (input.asked("after"), input.asked("type"));
            ok(deliveries::feed(records, org, after, kind, limit).await?)
        }
        Run::SendEvent => made(take_in(records, caller, &input.body, correlation).await?),
        Run::Webhooks => {
            let all = hooks::all(records, org).await?;
            ok(json!({ "items": all.iter().map(hooks::view).collect::<Vec<_>>() }))
        }
        Run::CreateWebhook => {
            let (hook, secret) = hooks::create(records, org, &change(input)?, &actor).await?;
            made(json!({ "webhook": hooks::view(&hook), "secret": secret }))
        }
        Run::UpdateWebhook => {
            let hook = hooks::change(records, org, id, &change(input)?, &actor).await?;
            ok(hooks::view(&hook))
        }
        Run::DeleteWebhook => {
            hooks::remove(records, org, id, &actor).await?;
            ok(json!({ "deleted": id }))
        }
        Run::TestWebhook => ok(deliveries::test(records, net, org, id, &actor.email).await?),
        Run::Deliveries => ok(list_deliveries(records, org, input).await?),
        // A key's call goes to `records::run`. A test has no key, so nobody allowed it any records.
        Run::Records(_) => {
            return Err(ApiError::bad_request("Records are only for a call with a key.").into());
        }
        Run::RetryDelivery => ok(deliveries::retry(records, org, id).await?),
    })
}

fn change(input: &Input) -> Result<Change, Refusal> {
    serde_json::from_value(Value::Object(input.body.clone())).map_err(|e| {
        Refusal::new(
            StatusCode::BAD_REQUEST,
            "bad_request",
            line(&format!("The body does not fit: {e}."), 200),
        )
    })
}

fn whoami(caller: &Caller) -> Value {
    let key = caller.key.as_ref().map(|k| {
        let v = &k.values;
        json!({
            "id": k.id, "name": v.get("name"), "prefix": v.get("keyPrefix"), "scopes": caller.scopes(),
            "records": records::of(v),
            "expiresOn": v.get("expiresOn"),
            "client": caller.client.as_ref().and_then(|c| c.values.get("name")),
        })
    });
    json!({ "organization": { "slug": caller.org, "name": caller.org_name }, "key": key })
}

async fn list_deliveries(records: &Records, org: &str, input: &Input) -> Result<Value, Refusal> {
    let page = input.asked("page").parse::<u64>().unwrap_or(1).max(1);
    let filters = ["webhook", "status"]
        .iter()
        .map(|k| ((*k).to_owned(), input.asked(k).to_owned()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let query = ListQuery {
        page,
        page_size: 25,
        filters,
        ..ListQuery::default()
    };
    let (rows, total) = records.list(org, crate::common::DELIVERIES, &query).await?;
    let items: Vec<Value> = rows.iter().map(delivery).collect();
    Ok(json!({ "items": items, "total": total, "page": page }))
}

/// A delivery as the API and AI apps see it: no body, it can be long.
pub fn delivery(r: &RecordView) -> Value {
    let v = &r.values;
    json!({
        "id": r.id, "webhook": v.get("webhook"), "event": v.get("event"), "eventId": v.get("eventId"),
        "status": v.get("status"), "attempts": v.get("attempts"), "statusCode": v.get("statusCode"),
        "error": v.get("error"), "createdAt": r.created_at, "nextAttemptAt": v.get("nextAttemptAt"),
        "deliveredAt": v.get("deliveredAt"), "test": v.get("test"),
    })
}

/// Keeps an event another app sent. The same type and reference of one client is one record.
async fn take_in(
    records: &Records,
    caller: &Caller,
    body: &Map<String, Value>,
    correlation: &str,
) -> Result<Value, Refusal> {
    let kind = line(text(body, "type"), 120);
    // Many apps number what they send: 1042 is as good as "1042".
    let reference = match body.get("reference") {
        Some(Value::Number(n)) => n.to_string(),
        _ => line(text(body, "reference"), 120),
    };
    let title = Some(line(text(body, "title"), 200)).filter(|t| !t.is_empty());
    let data = body.get("data").filter(|d| !d.is_null());
    let data = data.map(|d| serde_json::to_string_pretty(d).unwrap_or_default());
    let mut wrong = Map::new();
    if kind.is_empty() {
        wrong.insert(
            "type".into(),
            json!("Say what happened, such as order.paid."),
        );
    }
    if data.as_ref().is_some_and(|d| d.chars().count() > 10_000) {
        wrong.insert("data".into(), json!("Use at most 10,000 characters."));
    }
    if !wrong.is_empty() {
        return Err(Refusal {
            fields: Some(Value::Object(wrong)),
            ..Refusal::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid",
                "Check the highlighted fields.",
            )
        });
    }
    let client = caller.client.as_ref().map_or("", |c| c.id.as_str());
    let key = caller.key.as_ref().map_or("", |k| k.id.as_str());
    let from = if client.is_empty() { key } else { client };
    let source = (!reference.is_empty())
        .then(|| format!("in:{}", token_hash(&format!("{from}|{kind}|{reference}"))));
    let told = |r: &RecordView, repeated: bool| json!({ "id": r.id, "type": kind, "reference": reference, "repeated": repeated });
    if let Some(s) = &source
        && let Some(r) = records.find_by_source(&caller.org, INCOMING, s).await?
    {
        return Ok(told(&r, true));
    }
    let mut v = Map::new();
    v.insert("name".into(), json!(title.unwrap_or_else(|| kind.clone())));
    v.insert("type".into(), json!(kind));
    v.insert("correlationId".into(), json!(correlation));
    v.insert("occurredAt".into(), json!(now()));
    for (k, value) in [
        ("reference", reference.as_str()),
        ("client", client),
        ("apiKey", key),
        ("data", data.as_deref().unwrap_or_default()),
    ] {
        if !value.is_empty() {
            v.insert(k.into(), json!(value));
        }
    }
    let made = records
        .create(&caller.org, INCOMING, &v, source, &caller.actor())
        .await?;
    Ok(told(&made, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(values: Value) -> RecordView {
        serde_json::from_value::<Map<String, Value>>(values)
            .map(|values| RecordView {
                id: "x".into(),
                values,
                created_at: String::new(),
                updated_at: String::new(),
                created_by: String::new(),
                updated_by: String::new(),
                version: 1,
                deleted_at: None,
                source: None,
                refs: Map::new(),
            })
            .unwrap()
    }

    #[test]
    fn a_client_narrows_what_its_keys_may_do() {
        let mut caller = Caller {
            key: Some(record(json!({ "scopes": ["read", "events"] }))),
            ..Caller::default()
        };
        assert_eq!(caller.scopes(), ["read", "events"]);
        caller.client = Some(record(json!({ "scopes": [] })));
        assert_eq!(caller.scopes(), ["read", "events"], "no list: no limit");
        caller.client = Some(record(json!({ "scopes": ["read", "webhooks"] })));
        assert_eq!(caller.scopes(), ["read"]);
        assert!(caller.may(catalogue::by_id("portals").unwrap()));
        assert!(!caller.may(catalogue::by_id("events").unwrap()));
        assert!(
            caller.may(catalogue::by_id("whoami").unwrap()),
            "no scope needed"
        );
    }

    #[test]
    fn every_error_has_a_code_from_the_docs() {
        for status in [400, 403, 404, 409, 422, 429, 500, 503] {
            let e = ApiError::new(StatusCode::from_u16(status).unwrap(), "x");
            let r = Refusal::from(e);
            assert!(catalogue::ERRORS.iter().any(|(_, c, _)| *c == r.code));
            assert_eq!(r.body("abc")["correlationId"], "abc");
        }
    }
}
