//! Calls between the platform's own services on its private network, such as the reel renderer
//! (`core/platform/workers/reel-render`) reading an export job from Marketing and keeping the video in Uploads.
//!
//! The calling service sends `Authorization: Bearer <INTERNAL_TOKEN>`, its name in `x-internal-service` and the person
//! it works for in `x-internal-actor`. The token is a secret that only the platform's services hold (`INTERNAL_TOKEN`,
//! at least 24 characters); without it set, a portal takes no internal calls at all. Nginx answers 404 to
//! `/api/internal/` from outside, so routes there never face the web.
//!
//! A service never gets more than the person it works for: [`org`] gives that person's access to the organization in
//! this portal, as their own sign-in would.
//!
//! [`routes`] opens the records of a portal that way: the Developers portal reads, makes and changes records with them
//! for an app that has an organization's API key. They hold a call to the rules of the generic records API and to three
//! more, because the answer leaves the platform: a module that only its portal's own actions change can only be read, a
//! `private` field is never shown and never taken, and nothing can be deleted. They do not take `INTERNAL_TOKEN` but
//! [`records_token`], another one for every portal, so what one portal holds opens the records of no other.

use crate::auth::User;
use crate::catalog::catalog;
use crate::error::{ApiError, ApiResult};
use crate::extension::{Draft, Via, WriteKind};
use crate::http::{AppState, generic_write, list_query, module_owner, stamp_owner};
use crate::links::{hide_links, token_hash};
use crate::records::{Actor, Outcome, RecordView, Records};
use crate::tenancy::{self, OrgAccess};
use crate::values::FieldErrors;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::Sha256;
use std::collections::HashMap;

pub const SERVICE: &str = "x-internal-service";
pub const ACTOR: &str = "x-internal-actor";
/// The token of [`crate::config::Config::for_tests`], for tests of internal calls.
#[cfg(any(test, feature = "testing"))]
pub const TEST_TOKEN: &str = "internal-token-of-the-tests-0123456789";

/// Where a portal's service is on the private network (`PRIVATE_URL_PATTERN`, with `{id}` for the portal). In development
/// it is the portal's own address.
pub fn address(portal: &str) -> String {
    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    if let Some(pattern) = set("PRIVATE_URL_PATTERN") {
        return pattern.replace("{id}", portal);
    }
    if set("PORTAL_DEV").is_some_and(|v| v == "1" || v == "true") {
        return crate::config::portal_url(portal);
    }
    format!("http://portal-{portal}:8080")
}

/// The secret that opens the records of `portal`, made from the key (`RECORDS_KEY`) that only the Developers portal
/// holds. deploy.sh gives each portal its own as `RECORDS_TOKEN`. The AI portal's `FILES_KEY` and the `FILES_TOKEN` of
/// each portal are made the same way ([`crate::file_checks`]).
pub fn records_token(key: &str, portal: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes())
        .unwrap_or_else(|_| unreachable!("HMAC takes a key of any length"));
    mac.update(portal.as_bytes());
    let made = mac.finalize().into_bytes();
    made.iter().map(|b| format!("{b:02x}")).collect()
}

/// A service of the platform, and the person it works for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub actor: String,
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)?
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// Who calls. `None`: not an internal call (no `x-internal-service`), so the usual sign-in applies. An internal call
/// with a wrong token, no token configured here, a bad service name or no actor is refused.
pub fn caller(expected: Option<&str>, headers: &HeaderMap) -> ApiResult<Option<Service>> {
    let Some(name) = header(headers, SERVICE) else {
        return Ok(None);
    };
    let auth = header(headers, "authorization");
    if !expected.is_some_and(|t| crate::token_matches(t, auth)) {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "This internal call is not allowed.",
        ));
    }
    let named = name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let actor = header(headers, ACTOR).unwrap_or_default().to_lowercase();
    if !named || !crate::values::is_email(&actor) {
        return Err(ApiError::bad_request(
            "An internal call names its service and the person it works for.",
        ));
    }
    Ok(Some(Service {
        name: name.to_owned(),
        actor,
    }))
}

/// The person a service works for, and their access to the organization in this portal.
pub async fn org(s: &AppState, svc: &Service, slug: &str) -> ApiResult<(User, OrgAccess)> {
    let user = User {
        email: svc.actor.clone(),
        name: svc.actor.clone(),
        admin: false,
    };
    let portal = &s.records.def.id;
    tenancy::access(&s.records.db, &user, portal, slug, &catalog().ids())
        .await?
        .map(|access| (user, access))
        .ok_or_else(|| {
            ApiError::forbidden(format!(
                "{} has no access to this organization in {portal}.",
                svc.actor
            ))
        })
}

/// The internal call's service and organization access, or the signed-in person's: routes that a service may call too.
pub async fn or_signed_in(
    s: &AppState,
    headers: &HeaderMap,
    slug: &str,
) -> ApiResult<(User, OrgAccess)> {
    match caller(s.cfg.internal_token.as_deref(), headers)? {
        Some(svc) => org(s, &svc, slug).await,
        None => s.org(headers, slug).await,
    }
}

/// An internal call, and nothing else: for routes under `/api/internal/`. Without the header it is not there at all.
pub fn only(s: &AppState, headers: &HeaderMap) -> ApiResult<Service> {
    caller(s.cfg.internal_token.as_deref(), headers)?
        .ok_or_else(|| ApiError::not_found("Not found."))
}

// ---- Records, for the person a service works for ----

/// The records of this portal for the platform's own services, under `/api`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/o/{org}/m/{module}", get(list).post(create))
        .route("/internal/o/{org}/m/{module}/{id}", get(read).put(update))
}

/// Who writes, and the email their view of the module is limited to.
struct Admitted {
    service: String,
    email: String,
    owner: Option<String>,
}

/// Lets a service at the records of `module`, as far as its person may go: access to the portal, the pages a member is
/// limited to and "only read" (`access.rs`), modules for the platform team, and modules only the portal itself changes.
async fn admit(
    s: &AppState,
    headers: &HeaderMap,
    slug: &str,
    module: &str,
    writes: bool,
) -> ApiResult<Admitted> {
    let svc = caller(s.cfg.records_token.as_deref(), headers)?
        .ok_or_else(|| ApiError::not_found("Not found."))?;
    let (user, access) = org(s, &svc, slug).await?;
    let owner = module_owner(&s.records, &user, &access, module)?;
    if writes {
        generic_write(&s.records, module)?;
    }
    if let Some(limits) = crate::access::of(&s.records, &user, slug).await? {
        if !limits.opens(&s.records.def, module) {
            return Err(ApiError::forbidden(format!(
                "{} cannot open this page.",
                user.email
            )));
        }
        if writes && limits.read_only {
            return Err(ApiError::forbidden(format!(
                "{} can only read in this portal.",
                user.email
            )));
        }
    }
    Ok(Admitted {
        service: svc.name,
        email: user.email,
        owner,
    })
}

/// A record as it may leave the platform.
fn shown(records: &Records, module: &str, r: &RecordView) -> Value {
    let mut values = Value::Object(records.shareable(module, &r.values));
    hide_links(&mut values);
    json!({
        "id": r.id, "values": values, "version": r.version, "createdAt": r.created_at, "updatedAt": r.updated_at,
    })
}

/// Is `key` a field that may be used from outside?
fn open_field(records: &Records, module: &str, key: &str) -> ApiResult<bool> {
    Ok(records
        .module(module)?
        .field(key)
        .is_some_and(|f| !f.private))
}

/// Refuses values of fields that are private or not there, by name.
fn check_fields(records: &Records, module: &str, values: &Map<String, Value>) -> ApiResult<()> {
    let mut wrong = FieldErrors::new();
    for key in values.keys() {
        if !open_field(records, module, key)? {
            wrong.insert(key.clone(), "An app cannot use this field.".into());
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(wrong))
    }
}

/// The record, when it is not deleted and the person may see it.
async fn visible(
    s: &AppState,
    slug: &str,
    module: &str,
    id: &str,
    who: &Admitted,
) -> ApiResult<RecordView> {
    let m = s.records.module(module)?;
    s.records
        .get(slug, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none() && Records::owns(m, who.owner.as_deref(), r))
        .ok_or_else(|| ApiError::not_found("This record does not exist."))
}

async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((slug, module)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let who = admit(&s, &headers, &slug, &module, false).await?;
    let mut query = list_query(&q)?;
    // The order of a list tells something about the values it is sorted by.
    let times = ["createdAt", "updatedAt"];
    let sort = query.sort.iter().filter(|f| !times.contains(&f.as_str()));
    for key in sort.chain(query.filters.iter().map(|(k, _)| k)) {
        if !open_field(&s.records, &module, key)? {
            return Err(ApiError::bad_request(format!(
                "Cannot sort or filter by {key}."
            )));
        }
    }
    query.owner = who.owner;
    query.shareable = true;
    query.deleted = false;
    let (found, total) = s.records.list(&slug, &module, &query).await?;
    let items: Vec<Value> = found
        .iter()
        .map(|r| shown(&s.records, &module, r))
        .collect();
    Ok(Json(json!({
        "items": items, "total": total, "page": query.page, "pageSize": query.page_size,
    })))
}

async fn read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((slug, module, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let who = admit(&s, &headers, &slug, &module, false).await?;
    let found = visible(&s, &slug, &module, &id, &who).await?;
    Ok(Json(shown(&s.records, &module, &found)))
}

/// Puts the person in as the owner where they must be, and lets the portal's extension look, as for a write of theirs
/// in the portal.
async fn prepared(
    s: &AppState,
    slug: &str,
    module: &str,
    current: Option<RecordView>,
    mut values: Map<String, Value>,
    who: &Admitted,
) -> ApiResult<Map<String, Value>> {
    stamp_owner(&s.records, module, who.owner.as_deref(), &mut values)?;
    let kind = if current.is_some() {
        WriteKind::Update
    } else {
        WriteKind::Create
    };
    s.records
        .prepare(Draft {
            org: slug.to_owned(),
            module: module.to_owned(),
            via: Via::Api,
            kind,
            actor: who.email.clone(),
            current,
            values,
        })
        .await
}

#[derive(Deserialize)]
struct NewRecord {
    values: Map<String, Value>,
    /// The caller's own id of it: the same one again answers the record that is there.
    #[serde(default)]
    reference: Option<String>,
}

async fn create(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((slug, module)): Path<(String, String)>,
    Json(body): Json<NewRecord>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = admit(&s, &headers, &slug, &module, true).await?;
    let source = body
        .reference
        .filter(|r| !r.is_empty())
        .map(|r| format!("{}.api-records:{}", who.service, token_hash(&r)));
    let told = |r: &RecordView, repeated: bool| {
        let mut v = shown(&s.records, &module, r);
        v["repeated"] = json!(repeated);
        Json(v)
    };
    if let Some(source) = &source
        && let Some(made) = s.records.find_by_source(&slug, &module, source).await?
    {
        let made = visible(&s, &slug, &module, &made.id, &who).await?;
        return Ok((StatusCode::OK, told(&made, true)));
    }
    check_fields(&s.records, &module, &body.values)?;
    let values = prepared(&s, &slug, &module, None, body.values, &who).await?;
    let by = Actor::person(&who.email);
    let made = s
        .records
        .create(&slug, &module, &values, source, &by)
        .await?;
    Ok((StatusCode::CREATED, told(&made, false)))
}

#[derive(Deserialize)]
struct Changed {
    /// Only what changes; the other fields stay.
    values: Map<String, Value>,
    version: i64,
}

/// A conflict without the record as it is now: [`ApiError::conflict`] would show its private fields.
fn stale(version: i64) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        format!("This record was changed since you read it: it has version {version} now."),
    )
}

async fn update(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((slug, module, id)): Path<(String, String, String)>,
    Json(body): Json<Changed>,
) -> ApiResult<Json<Value>> {
    let who = admit(&s, &headers, &slug, &module, true).await?;
    check_fields(&s.records, &module, &body.values)?;
    let current = visible(&s, &slug, &module, &id, &who).await?;
    if current.version != body.version {
        return Err(stale(current.version));
    }
    let mut values = current.values.clone();
    values.extend(body.values);
    let values = prepared(&s, &slug, &module, Some(current), values, &who).await?;
    let by = Actor::person(&who.email);
    let saved = s
        .records
        .update(&slug, &module, &id, &values, body.version, &by)
        .await?;
    match saved {
        Outcome::Done(r) => Ok(Json(shown(&s.records, &module, &r))),
        Outcome::Conflict(now) => Err(stale(now.version)),
        Outcome::NotFound => Err(ApiError::not_found("This record does not exist.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    const TOKEN: &str = TEST_TOKEN;

    fn with(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn an_internal_call_carries_the_token_its_name_and_a_person() {
        let bearer = format!("Bearer {TOKEN}");
        let good = with(&[
            ("authorization", &bearer),
            (SERVICE, "reel-render"),
            (ACTOR, " Asha@Acme.com "),
        ]);
        assert_eq!(
            caller(Some(TOKEN), &good).unwrap(),
            Some(Service {
                name: "reel-render".into(),
                actor: "asha@acme.com".into()
            })
        );
        assert_eq!(
            caller(Some(TOKEN), &with(&[("authorization", &bearer)])).unwrap(),
            None
        );
        assert_eq!(caller(None, &HeaderMap::new()).unwrap(), None);
        for (expected, h) in [
            (None, good.clone()),
            (
                Some(TOKEN),
                with(&[
                    ("authorization", "Bearer nope"),
                    (SERVICE, "reel-render"),
                    (ACTOR, "a@b.co"),
                ]),
            ),
            (
                Some(TOKEN),
                with(&[(SERVICE, "reel-render"), (ACTOR, "a@b.co")]),
            ),
        ] {
            assert_eq!(caller(expected, &h).unwrap_err().status.as_u16(), 401);
        }
        for (name, actor) in [
            ("Reel Render", "a@b.co"),
            (&"x".repeat(41) as &str, "a@b.co"),
            ("reel-render", "nobody"),
        ] {
            let h = with(&[("authorization", &bearer), (SERVICE, name), (ACTOR, actor)]);
            assert_eq!(caller(Some(TOKEN), &h).unwrap_err().status.as_u16(), 400);
        }
        let no_actor = with(&[("authorization", &bearer), (SERVICE, "reel-render")]);
        assert_eq!(
            caller(Some(TOKEN), &no_actor).unwrap_err().status.as_u16(),
            400
        );
    }

    #[tokio::test]
    async fn a_service_gets_only_what_its_person_has_here() {
        use crate::testing::{Harness, member_event, org_event, sso};
        let h = Harness::new(crate::testdata::OWNED, true, false).await;
        h.send(org_event("acme", 1, "Acme")).await;
        h.send(member_event(
            "acme",
            "asha@acme.com",
            "member",
            &["employee"],
            1,
        ))
        .await;
        let bearer = format!("Bearer {TOKEN}");
        let as_of = |who: &str| {
            with(&[
                ("authorization", &bearer),
                (SERVICE, "reel-render"),
                (ACTOR, who),
            ])
        };
        let s = &h.state;
        let (user, access) = or_signed_in(s, &as_of("asha@acme.com"), "acme")
            .await
            .unwrap();
        assert_eq!(
            (user.email.as_str(), access.role.as_str()),
            ("asha@acme.com", "member")
        );
        let refused = or_signed_in(s, &as_of("eve@else.com"), "acme")
            .await
            .unwrap_err();
        assert_eq!(refused.status.as_u16(), 403);
        let cookie = format!("{}={}", crate::auth::COOKIE, sso("asha@acme.com", false));
        let signed_in = with(&[("cookie", &cookie)]);
        assert_eq!(
            or_signed_in(s, &signed_in, "acme").await.unwrap().0.email,
            "asha@acme.com"
        );
        assert_eq!(only(s, &signed_in).unwrap_err().status.as_u16(), 404);
        assert_eq!(
            only(s, &as_of("asha@acme.com")).unwrap().name,
            "reel-render"
        );
        h.drop().await;
    }

    /// Notes with a private field, a module of owned records and one only the portal itself changes.
    const NOTES: &str = r#"{
      "id": "crm", "name": "CRM", "description": "Sales.",
      "modules": [{
        "id": "notes", "name": "Notes", "singular": "Note", "description": "Notes.", "titleField": "name",
        "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [
          { "key": "name", "label": "Name", "type": "text", "required": true, "list": true, "search": true },
          { "key": "code", "label": "Code", "type": "text", "pattern": "^[A-Z]{3}$", "patternMessage": "Three capitals" },
          { "key": "pay", "label": "Pay", "type": "text", "search": true, "private": true }
        ]
      }, {
        "id": "claims", "name": "Claims", "singular": "Claim", "description": "Claims.", "titleField": "name", "owner": "of",
        "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [
          { "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
          { "key": "of", "label": "Of", "type": "email", "required": true }
        ]
      }, {
        "id": "runs", "name": "Runs", "singular": "Run", "description": "Runs.", "titleField": "name", "writes": "extension",
        "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [
          { "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
          { "key": "note", "label": "Note", "type": "text" }
        ]
      }],
      "kpis": [{ "id": "n", "label": "Notes", "module": "notes", "kind": "count", "format": "number", "hint": "All", "featured": true }],
      "widgets": [],
      "sections": [{ "id": "overview", "label": "Overview", "kind": "overview" },
                   { "id": "notes", "label": "Notes", "kind": "module", "module": "notes" },
                   { "id": "claims", "label": "Claims", "kind": "module", "module": "claims" },
                   { "id": "runs", "label": "Runs", "kind": "module", "module": "runs" }]
    }"#;

    async fn notes() -> crate::testing::Harness {
        use crate::testing::{Harness, member_event, org_event};
        let h = Harness::new(NOTES, true, true).await;
        for org in ["acme", "beta"] {
            h.send(org_event(org, 1, org)).await;
        }
        for (org, who, role) in [
            ("acme", "olga@acme.com", "owner"),
            ("acme", "max@acme.com", "member"),
            ("beta", "bea@beta.com", "owner"),
        ] {
            h.send(member_event(org, who, role, &["crm"], 1)).await;
        }
        h
    }

    /// A call of a service for `who`, straight at [`routes`].
    async fn ask(
        h: &crate::testing::Harness,
        who: &str,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        use axum::body::Body;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let app = routes().with_state(h.state.clone());
        let mut req = axum::http::Request::builder()
            .method(method)
            .uri(format!("/internal/o/{path}"))
            .header("content-type", "application/json");
        if !who.is_empty() {
            req = req
                .header(
                    "authorization",
                    format!("Bearer {}", records_token(TOKEN, "crm")),
                )
                .header(SERVICE, "developers")
                .header(ACTOR, who);
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status().as_u16();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn a_service_reads_makes_and_changes_records_as_its_person() {
        let h = notes().await;
        let olga = "olga@acme.com";
        let new = json!({ "values": { "name": "One", "code": "ABC" }, "reference": "r1" });
        let (s, one) = ask(&h, olga, "POST", "acme/m/notes", Some(new.clone())).await;
        assert_eq!((s, &one["repeated"]), (201, &json!(false)), "{one}");
        let (s, again) = ask(&h, olga, "POST", "acme/m/notes", Some(new)).await;
        assert_eq!(
            (s, &again["repeated"], &again["id"]),
            (200, &json!(true), &one["id"])
        );
        let id = one["id"].as_str().unwrap();
        let path = format!("acme/m/notes/{id}");
        let (_, found) = ask(&h, olga, "GET", "acme/m/notes?q=one", None).await;
        assert_eq!(
            (&found["total"], &found["items"][0]["id"]),
            (&json!(1), &one["id"])
        );

        let change = |name: &str, version: i64| {
            Some(json!({ "values": { "name": name }, "version": version }))
        };
        let (s, two) = ask(&h, olga, "PUT", &path, change("Two", 1)).await;
        assert_eq!((s, &two["version"]), (200, &json!(2)), "{two}");
        assert_eq!(two["values"]["code"], "ABC", "what is not sent stays");
        let (s, stale) = ask(&h, olga, "PUT", &path, change("Three", 1)).await;
        assert_eq!((s, &stale["current"]), (409, &Value::Null), "{stale}");
        // The rules of the module, and the event and the row in the change log of any other write.
        let bad = json!({ "values": { "name": "", "code": "abc" } });
        let (s, bad) = ask(&h, olga, "POST", "acme/m/notes", Some(bad)).await;
        assert_eq!((s, &bad["fields"]["code"]), (422, &json!("Three capitals")));
        assert_eq!(h.told("crm.notes.created").await.len(), 1);
        assert_eq!(h.told("crm.notes.updated").await.len(), 1);
        let log = h
            .records
            .db
            .collection::<mongodb::bson::Document>(crate::changes::CHANGES);
        assert_eq!(
            log.count_documents(mongodb::bson::doc! {}).await.unwrap(),
            2
        );
        // Nothing can be deleted.
        assert_eq!(ask(&h, olga, "DELETE", &path, None).await.0, 405);
        assert_eq!(ask(&h, "", "GET", &path, None).await.0, 404);
        h.drop().await;
    }

    #[tokio::test]
    async fn what_is_private_or_closed_stays_so() {
        let h = notes().await;
        let olga = "olga@acme.com";
        let by = Actor::person(olga);
        let secret = json!({ "name": "One", "pay": "9000" });
        let secret = secret.as_object().unwrap();
        let made = h.records.create("acme", "notes", secret, None, &by).await;
        let id = made.unwrap().id;
        let path = format!("acme/m/notes/{id}");
        let (_, one) = ask(&h, olga, "GET", &path, None).await;
        assert_eq!(one["values"]["name"], "One");
        assert!(one["values"].get("pay").is_none(), "{one}");
        let (_, none) = ask(&h, olga, "GET", "acme/m/notes?q=9000", None).await;
        assert_eq!(none["total"], 0, "a search does not find it either");
        assert_eq!(
            ask(&h, olga, "GET", "acme/m/notes?sort=pay", None).await.0,
            400
        );
        for key in ["pay", "nope"] {
            let body = json!({ "values": { key: "1" }, "version": 1 });
            let (s, e) = ask(&h, olga, "PUT", &path, Some(body)).await;
            assert_eq!((s, e["fields"][key].is_string()), (422, true), "{key}: {e}");
        }
        let body = json!({ "values": { "name": "Two" }, "version": 1 });
        let (s, two) = ask(&h, olga, "PUT", &path, Some(body)).await;
        assert!(s == 200 && two["values"].get("pay").is_none(), "{two}");
        let kept = h.records.get("acme", "notes", &id).await.unwrap().unwrap();
        assert_eq!(kept.values["pay"], "9000", "a change leaves it alone");
        // What only the portal itself changes can be read.
        assert_eq!(ask(&h, olga, "GET", "acme/m/runs", None).await.0, 200);
        let run = Some(json!({ "values": { "name": "x" } }));
        assert_eq!(ask(&h, olga, "POST", "acme/m/runs", run).await.0, 403);
        assert_eq!(ask(&h, olga, "GET", "acme/m/none", None).await.0, 404);
        h.drop().await;
    }

    #[tokio::test]
    async fn the_token_of_the_services_or_of_another_portal_opens_no_records() {
        let h = notes().await;
        for (token, status) in [
            (records_token(TOKEN, "crm"), 200),
            (records_token(TOKEN, "hr"), 401),
            (TOKEN.to_owned(), 401),
        ] {
            let req = axum::http::Request::builder()
                .uri("/api/internal/o/acme/m/notes")
                .header("authorization", format!("Bearer {token}"))
                .header(SERVICE, "developers")
                .header(ACTOR, "olga@acme.com")
                .body(axum::body::Body::empty())
                .unwrap();
            let app = crate::http::router(h.state.clone());
            let res = tower::ServiceExt::oneshot(app, req).await.unwrap();
            assert_eq!(res.status().as_u16(), status);
        }
        h.drop().await;
    }

    #[tokio::test]
    async fn nobody_gets_further_than_in_the_portal() {
        let h = notes().await;
        let body = |name: &str| Some(json!({ "values": { "name": name } }));
        let (_, one) = ask(&h, "olga@acme.com", "POST", "acme/m/notes", body("One")).await;
        let id = one["id"].as_str().unwrap();
        // Another organization, by its own address and through the id.
        let bea = "bea@beta.com";
        for path in ["acme/m/notes".to_owned(), format!("acme/m/notes/{id}")] {
            assert_eq!(ask(&h, bea, "GET", &path, None).await.0, 403, "{path}");
        }
        assert_eq!(ask(&h, bea, "POST", "acme/m/notes", body("x")).await.0, 403);
        let change = Some(json!({ "values": { "name": "x" }, "version": 1 }));
        let theirs = format!("beta/m/notes/{id}");
        assert_eq!(ask(&h, bea, "GET", &theirs, None).await.0, 404);
        assert_eq!(ask(&h, bea, "PUT", &theirs, change).await.0, 404);
        let (_, none) = ask(&h, bea, "GET", "beta/m/notes", None).await;
        assert_eq!(none["total"], 0);

        // A member has their own claims only, whatever they send.
        let (max, all) = ("max@acme.com", "acme/m/claims");
        let of = json!({ "values": { "name": "Mine", "of": "olga@acme.com" } });
        let (_, theirs) = ask(&h, "olga@acme.com", "POST", all, Some(of.clone())).await;
        let (s, mine) = ask(&h, max, "POST", all, Some(of)).await;
        assert_eq!((s, &mine["values"]["of"]), (201, &json!(max)), "{mine}");
        assert_eq!(ask(&h, max, "GET", all, None).await.1["total"], 1);
        let path = format!("{all}/{}", theirs["id"].as_str().unwrap());
        assert_eq!(ask(&h, max, "GET", &path, None).await.0, 404);

        // Told to only read, and to open one page.
        let owner = crate::testing::sso("olga@acme.com", false);
        let limits = json!({ "readOnly": true, "pages": ["notes"] });
        let path = "/api/o/acme/access/max@acme.com";
        let put = axum::http::Method::PUT;
        let (s, _) = h.call(put, path, Some(limits), Some(&owner)).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(ask(&h, max, "GET", "acme/m/notes", None).await.0, 200);
        assert_eq!(ask(&h, max, "POST", "acme/m/notes", body("x")).await.0, 403);
        assert_eq!(ask(&h, max, "GET", all, None).await.0, 403);
        h.drop().await;
    }
}
