//! The Developers API end to end against MongoDB (`TEST_MONGODB_URI`): owners make, rotate and revoke keys; a key
//! answers `GET /api/v1/whoami` until it is revoked, expires or its client is suspended; every call is logged.

use crate::Developers;
use crate::common::{HASHES, today};
use crate::keys;
use crate::net::Net;
use crate::records::Inside;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use mongodb::bson::{Document, doc};
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub owner: String,
    pub member: String,
    /// The owner of another organization.
    pub other: String,
}

impl World {
    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    /// A call of the key API, as another app makes it: no cookie, no portal header.
    pub async fn api(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, HeaderMap, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("x-forwarded-for", "203.0.113.7");
        if let Some(k) = key {
            req = req.header("x-api-key", k);
        }
        let body = body.map_or_else(Body::empty, |b| match b {
            Value::String(raw) => Body::from(raw),
            json => Body::from(json.to_string()),
        });
        let res = self.h.app.clone().oneshot(req.body(body).unwrap()).await;
        let res = res.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, body)
    }

    async fn whoami(&self, key: Option<&str>) -> (StatusCode, Value) {
        let (status, _, body) = self.api("GET", "/whoami", key, None).await;
        (status, body)
    }

    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("olga@acme.com"))
            .await
            .unwrap()
            .id
    }

    pub async fn requests(&self) -> Vec<Value> {
        let (_, page) = self
            .call(
                &self.owner,
                Method::GET,
                "/m/api-requests?pageSize=100",
                None,
            )
            .await;
        page["items"].as_array().unwrap().clone()
    }

    pub async fn make_key(&self, body: Value) -> (String, String) {
        let (s, made) = self
            .call(&self.owner, Method::POST, "/keys", Some(body))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{made}");
        (
            made["key"]["id"].as_str().unwrap().to_owned(),
            made["secret"].as_str().unwrap().to_owned(),
        )
    }
}

pub async fn world() -> World {
    world_with(None).await
}

/// `base`: where webhooks are really sent (a server of the test).
pub async fn world_with(base: Option<String>) -> World {
    world_at(base, None).await
}

/// `inside`: where the services of the other portals are, with `{id}` for the portal.
pub async fn world_at(base: Option<String>, inside: Option<String>) -> World {
    let ext = Developers {
        net: Net { base },
        inside: Inside {
            pattern: inside,
            key: Some(portal_engine::internal::TEST_TOKEN.into()),
        },
    };
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(ext))).await;
    h.send(org_event("beta", 1, "Beta")).await;
    h.send(member_event(
        "beta",
        "bea@beta.com",
        "owner",
        &["developers"],
        1,
    ))
    .await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(
        ORG,
        "olga@acme.com",
        "owner",
        &["developers"],
        1,
    ))
    .await;
    h.send(member_event(
        ORG,
        "max@acme.com",
        "member",
        &["developers"],
        1,
    ))
    .await;
    World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
        other: sso("bea@beta.com", false),
    }
}

#[tokio::test]
async fn a_key_is_shown_once_stored_as_a_hash_and_answers_whoami() {
    let w = world().await;
    let client = w
        .seed(
            "api-clients",
            json!({ "name": "Billing sync", "environment": "production", "status": "active" }),
        )
        .await;
    let (s, made) = w
        .call(
            &w.owner,
            Method::POST,
            "/keys",
            Some(json!({ "name": " CI key ", "client": client, "scopes": ["read", "write"] })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let secret = made["secret"].as_str().unwrap();
    assert!(
        secret.starts_with("dk_live_") && secret.len() == 56,
        "{secret}"
    );
    let key = &made["key"];
    assert_eq!(key["values"]["name"], "CI key");
    assert_eq!(key["values"]["keyPrefix"], &secret[..10]);
    assert_eq!(key["values"]["status"], "active");
    assert_eq!(key["refs"]["client"]["title"], "Billing sync");
    assert!(
        !key.to_string().contains(secret),
        "the record never holds the key"
    );

    // Only the hash is stored, and it is never the key.
    let stored: Vec<Document> = {
        use futures::TryStreamExt;
        w.h.records
            .db
            .collection::<Document>(HASHES)
            .find(doc! {})
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap()
    };
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].get_str("_id").unwrap(), keys::hash(secret));

    let (s, me) = w.whoami(Some(secret)).await;
    assert_eq!(s, StatusCode::OK, "{me}");
    assert_eq!(me["organization"]["slug"], ORG);
    assert_eq!(me["organization"]["name"], "Acme");
    assert_eq!(me["key"]["name"], "CI key");
    assert_eq!(me["key"]["scopes"], json!(["read", "write"]));
    assert_eq!(me["key"]["client"], "Billing sync");

    let logged = w.requests().await;
    assert_eq!(logged.len(), 1);
    let row = &logged[0]["values"];
    assert_eq!(row["outcome"], "success");
    assert_eq!(row["statusCode"], 200);
    assert_eq!(row["path"], "/api/v1/whoami");
    assert_eq!(row["ip"], "203.0.113.7");
    assert_eq!(row["apiKey"], key["id"]);
    assert_eq!(row["client"], client);
    assert!(row["correlationId"].is_string());

    let (_, listed) = w
        .call(
            &w.owner,
            Method::GET,
            &format!("/m/api-keys/{}", key["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert!(
        listed["values"]["lastUsedAt"].is_string(),
        "last use is stamped: {listed}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn unknown_and_missing_keys_are_refused_without_a_log() {
    let w = world().await;
    assert_eq!(w.whoami(None).await.0, StatusCode::UNAUTHORIZED);
    let (s, body) = w.whoami(Some("dk_live_definitely-not-a-key")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "This API key is not valid.");
    assert!(w.requests().await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn revoking_stops_the_key_and_a_second_revoke_is_refused() {
    let w = world().await;
    let (id, secret) = w.make_key(json!({ "name": "To revoke" })).await;
    let (s, revoked) = w
        .call(&w.owner, Method::POST, &format!("/keys/{id}/revoke"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{revoked}");
    assert_eq!(revoked["key"]["values"]["status"], "revoked");
    assert!(revoked["key"]["values"]["revokedAt"].is_string());
    let (s, _) = w
        .call(&w.owner, Method::POST, &format!("/keys/{id}/revoke"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        w.whoami(Some(&secret)).await.0,
        StatusCode::UNAUTHORIZED,
        "the hash is gone"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_key_revoked_on_its_record_is_refused_and_logged() {
    let w = world().await;
    let (id, secret) = w.make_key(json!({ "name": "Edited" })).await;
    let (_, rec) = w
        .call(&w.owner, Method::GET, &format!("/m/api-keys/{id}"), None)
        .await;
    let mut values = rec["values"].clone();
    values["status"] = json!("revoked");
    // Keys take no generic writes (a member could otherwise widen scopes or bring a revoked key back)…
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/m/api-keys/{id}"),
            Some(json!({ "values": values, "version": rec["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // …but a record revoked in the store (by the extension, or an operator) is honoured.
    let done =
        w.h.records
            .update(
                ORG,
                "api-keys",
                &id,
                values.as_object().unwrap(),
                rec["version"].as_i64().unwrap(),
                &portal_engine::records::Actor::person("ops@acme.com"),
            )
            .await
            .unwrap();
    assert!(matches!(done, portal_engine::records::Outcome::Done(_)));
    let (s, body) = w.whoami(Some(&secret)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "This API key was revoked.");
    let logged = w.requests().await;
    assert_eq!(logged[0]["values"]["outcome"], "refused");
    w.h.drop().await;
}

#[tokio::test]
async fn rotating_issues_a_new_key_and_retires_the_old_one() {
    let w = world().await;
    let (id, old) = w
        .make_key(json!({ "name": "Deploys", "scopes": ["write"], "expiresOn": "2099-01-01" }))
        .await;
    let (s, rotated) = w
        .call(&w.owner, Method::POST, &format!("/keys/{id}/rotate"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{rotated}");
    let fresh = rotated["secret"].as_str().unwrap();
    assert_ne!(fresh, old);
    assert_eq!(rotated["key"]["values"]["name"], "Deploys");
    assert_eq!(rotated["key"]["values"]["scopes"], json!(["write"]));
    assert_eq!(rotated["key"]["values"]["expiresOn"], "2099-01-01");
    assert_eq!(rotated["previous"]["values"]["status"], "revoked");
    assert_eq!(
        rotated["previous"]["values"]["replacedBy"],
        rotated["key"]["id"]
    );
    assert_eq!(w.whoami(Some(&old)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(w.whoami(Some(fresh)).await.0, StatusCode::OK);
    let (s, _) = w
        .call(&w.owner, Method::POST, &format!("/keys/{id}/rotate"), None)
        .await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "a revoked key cannot be rotated again"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_form_is_checked_and_members_cannot_manage_keys() {
    let w = world().await;
    let (s, body) = w
        .call(
            &w.owner,
            Method::POST,
            "/keys",
            Some(json!({ "name": "  ", "scopes": ["root"], "expiresOn": "2001-01-01" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["fields"]["name"], "Key name is required");
    assert_eq!(body["fields"]["scopes"], "Unknown scope: root");
    assert_eq!(body["fields"]["expiresOn"], "Pick today or a later day.");
    let (s, body) = w
        .call(
            &w.owner,
            Method::POST,
            "/keys",
            Some(json!({ "name": "x".repeat(81) })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["fields"]["name"],
        "Key name must be 80 characters or less"
    );
    let (s, body) = w
        .call(
            &w.owner,
            Method::POST,
            "/keys",
            Some(json!({ "name": "Linked", "client": "nope" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/keys",
            Some(json!({ "name": "Mine" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) =
        w.h.call(
            Method::POST,
            &format!("/api/o/{ORG}/keys"),
            Some(json!({ "name": "Anon" })),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (_, page) = w.call(&w.owner, Method::GET, "/m/api-keys", None).await;
    assert_eq!(page["total"], 0, "nothing was made");
    w.h.drop().await;
}

#[tokio::test]
async fn expired_keys_and_suspended_clients_are_refused() {
    let w = world().await;
    let (id, secret) = w
        .make_key(json!({ "name": "Short-lived", "expiresOn": today() }))
        .await;
    assert_eq!(
        w.whoami(Some(&secret)).await.0,
        StatusCode::OK,
        "works on its last day"
    );
    w.h.records
        .coll("api-keys")
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "values.expiresOn": "2001-01-01" } },
        )
        .await
        .unwrap();
    let (s, body) = w.whoami(Some(&secret)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "This API key has expired.");

    let client = w
        .seed(
            "api-clients",
            json!({ "name": "Paused partner", "environment": "sandbox", "status": "active" }),
        )
        .await;
    let (_, secret) = w
        .make_key(json!({ "name": "Partner", "client": client }))
        .await;
    let path = format!("/clients/{client}/status");
    let off = Some(json!({ "status": "suspended" }));
    let (s, _) = w.call(&w.owner, Method::POST, &path, off).await;
    assert_eq!(s, StatusCode::OK);
    let (s, body) = w.whoami(Some(&secret)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "The API client of this key is suspended.");
    w.h.drop().await;
}

#[tokio::test]
async fn the_client_rate_limit_refuses_calls_over_it() {
    let w = world().await;
    let client = w.seed("api-clients", json!({ "name": "Tight", "environment": "sandbox", "status": "active", "rateLimit": 2 })).await;
    let (_, secret) = w
        .make_key(json!({ "name": "Busy", "client": client }))
        .await;
    assert_eq!(w.whoami(Some(&secret)).await.0, StatusCode::OK);
    assert_eq!(w.whoami(Some(&secret)).await.0, StatusCode::OK);
    let (s, body) = w.whoami(Some(&secret)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{body}");
    let (s, stats) = w
        .call(&w.member, Method::GET, "/requests/stats?days=7", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(stats["total"], 3);
    assert_eq!(stats["failed"], 1);
    assert_eq!(stats["perDay"].as_array().unwrap().len(), 7);
    w.h.drop().await;
}
