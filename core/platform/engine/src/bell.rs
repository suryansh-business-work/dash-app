//! The bell of every portal: one list of what a person should know, whichever portal is open.
//!
//! The Employee portal keeps that list (its "Notices": what happened with a person's leave and money, and what other
//! portals wrote to them). This portal asks it there on the private network, for the person who is signed in here, and
//! passes on that some were read. It proves itself with its own `NOTICES_TOKEN`, made from the `NOTICES_KEY` that only
//! the Employee portal holds, the way of [`crate::internal::records_token`]. Without a token there is no bell.

use crate::config::Config;
use crate::error::{ApiError, ApiResult};
use crate::http::AppState;
use crate::internal::{ACTOR, SERVICE, Service, caller, records_token};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

/// The portal that keeps the notices.
pub const HOME: &str = "employee";
/// The key [`crate::config::Config::for_tests`] makes its token from.
#[cfg(any(test, feature = "testing"))]
pub const TEST_KEY: &str = "notices-key-of-the-tests-0123456789";
const PATIENCE: Duration = Duration::from_secs(8);
const AWAY: &str = "Your notifications cannot be loaded right now. Try again in a moment.";

/// Which notice was read; without an id, all of them.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Read {
    pub id: Option<String>,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/bell", get(list))
        .route("/o/{org}/bell/read", post(read))
}

/// Does this portal show the bell? The Employee portal has one of its own.
pub fn rings(cfg: &Config) -> bool {
    cfg.notices_token.is_some() && cfg.portal != HOME
}

/// The portal that asks for the notices of a person, checked against the key of the Employee portal.
pub fn asker(key: Option<&str>, headers: &HeaderMap) -> ApiResult<Service> {
    let name = headers.get(SERVICE).and_then(|v| v.to_str().ok());
    let token = key.zip(name).map(|(key, name)| records_token(key, name));
    caller(token.as_deref(), headers)?.ok_or_else(|| ApiError::not_found("Not found."))
}

fn away(e: &reqwest::Error) -> ApiError {
    tracing::warn!(error = %e, "the Employee portal did not answer about notices");
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, AWAY)
}

fn client() -> ApiResult<Client> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    if let Some(ready) = CLIENT.get() {
        return Ok(ready.clone());
    }
    let made = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(PATIENCE)
        .build()
        .map_err(|e| away(&e))?;
    Ok(CLIENT.get_or_init(|| made).clone())
}

/// Asks the Employee portal as the signed-in person.
async fn ask(
    s: &AppState,
    headers: &HeaderMap,
    org: &str,
    make: impl FnOnce(&Client, String) -> RequestBuilder,
) -> ApiResult<Json<Value>> {
    let (user, access) = s.org(headers, org).await?;
    let Some(token) = s.cfg.notices_token.as_deref().filter(|_| rings(&s.cfg)) else {
        return Err(ApiError::not_found("This portal has no bell."));
    };
    let home = format!(
        "{}/api/internal/o/{}/notices",
        s.cfg.notices_url, access.slug
    );
    let sent = make(&client()?, home)
        .bearer_auth(token)
        .header(SERVICE, &s.cfg.portal)
        // Every write of a portal asks for it (`http::write_guard`).
        .header("x-portal-request", "1")
        .header(ACTOR, &user.email);
    let answer = sent.send().await.map_err(|e| away(&e))?;
    let status = answer.status();
    if !status.is_success() {
        tracing::warn!(%status, "the Employee portal did not answer about notices");
        return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, AWAY));
    }
    answer.json().await.map(Json).map_err(|e| away(&e))
}

async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    ask(&s, &headers, &org, |c, home| c.get(home)).await
}

async fn read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(which): Json<Read>,
) -> ApiResult<Json<Value>> {
    ask(&s, &headers, &org, |c, home| {
        c.post(format!("{home}/read")).json(&which)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Harness, member_event, org_event, sso};
    use axum::http::Method;
    use serde_json::json;

    const CRM: &str = r#"{
      "id": "crm", "name": "CRM", "description": "Sales.",
      "modules": [{
        "id": "leads", "name": "Leads", "singular": "Lead", "description": "Leads.", "titleField": "name",
        "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [{ "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
                   { "key": "note", "label": "Note", "type": "text" }]
      }],
      "kpis": [{ "id": "n", "label": "Leads", "module": "leads", "kind": "count", "format": "number", "hint": "All", "featured": true }],
      "widgets": [],
      "sections": [{ "id": "overview", "label": "Overview", "kind": "overview" },
                   { "id": "leads", "label": "Leads", "kind": "module", "module": "leads" }]
    }"#;

    /// An Employee portal that tells who asked it for what.
    async fn employee() -> String {
        let all = get(|headers: HeaderMap, Path(org): Path<String>| async move {
            let svc = asker(Some(TEST_KEY), &headers)?;
            if org == "broken" {
                return Err(ApiError::forbidden("No."));
            }
            Ok(Json(
                json!({ "org": org, "from": svc.name, "for": svc.actor }),
            ))
        });
        let read = post(|Json(which): Json<Read>| async move { Json(json!({ "read": which.id })) });
        let app = Router::new()
            .route("/api/internal/o/{org}/notices", all)
            .route("/api/internal/o/{org}/notices/read", read);
        let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", door.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(door, app).await.unwrap() });
        at
    }

    #[tokio::test]
    async fn the_bell_asks_the_employee_portal_for_the_person_who_is_signed_in() {
        let mut h = Harness::new(CRM, true, true).await;
        for org in ["acme", "broken"] {
            h.send(org_event(org, 1, org)).await;
            h.send(member_event(org, "max@acme.com", "member", &["crm"], 1))
                .await;
        }
        let max = sso("max@acme.com", false);
        let see = "/api/o/acme/bell";
        // The Employee portal is not there.
        let (s, v) = h.call(Method::GET, see, None, Some(&max)).await;
        assert_eq!((s.as_u16(), &v["error"]), (503, &json!(AWAY)));

        let mut cfg = (*h.state.cfg).clone();
        cfg.notices_url = employee().await;
        h.state.cfg = cfg.clone().into();
        h.app = crate::http::router(h.state.clone());
        let (_, v) = h.call(Method::GET, see, None, Some(&max)).await;
        assert_eq!(
            v,
            json!({ "org": "acme", "from": "crm", "for": "max@acme.com" })
        );
        for body in [json!({ "id": "n1" }), json!({})] {
            let path = "/api/o/acme/bell/read";
            let (_, v) = h
                .call(Method::POST, path, Some(body.clone()), Some(&max))
                .await;
            assert_eq!(v, json!({ "read": body["id"] }));
        }
        let (s, _) = h
            .call(Method::GET, "/api/o/broken/bell", None, Some(&max))
            .await;
        assert_eq!(s, 503, "what it turned down is no concern of the person");
        let ann = sso("ann@else.com", false);
        let (s, _) = h.call(Method::GET, see, None, Some(&ann)).await;
        assert_eq!(s, 403);
        let (_, session) = h.call(Method::GET, "/api/session", None, Some(&max)).await;
        assert_eq!(session["bell"], true);

        cfg.notices_token = None;
        h.state.cfg = cfg.into();
        h.app = crate::http::router(h.state.clone());
        let (s, _) = h.call(Method::GET, see, None, Some(&max)).await;
        assert_eq!(s, 404);
        h.drop().await;
    }

    #[test]
    fn only_a_portal_with_its_own_token_may_ask() {
        let ask = |key: Option<&str>, name: &str, token: String| {
            let mut h = HeaderMap::new();
            if !name.is_empty() {
                h.insert(SERVICE, name.parse().unwrap());
            }
            h.insert(ACTOR, "Max@acme.com".parse().unwrap());
            h.insert("authorization", format!("Bearer {token}").parse().unwrap());
            asker(key, &h).map_err(|e| e.status.as_u16())
        };
        let crm = || records_token(TEST_KEY, "crm");
        let who = ask(Some(TEST_KEY), "crm", crm()).unwrap();
        assert_eq!(
            (who.name.as_str(), who.actor.as_str()),
            ("crm", "max@acme.com")
        );
        assert_eq!(ask(Some(TEST_KEY), "hr", crm()).unwrap_err(), 401);
        assert_eq!(ask(None, "crm", crm()).unwrap_err(), 401);
        assert_eq!(ask(Some(TEST_KEY), "", crm()).unwrap_err(), 404);
    }
}
