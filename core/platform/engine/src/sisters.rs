//! The other portals of the catalog calling this one from the browser, with the person's own sign-in.
//!
//! The search is open to them in every portal ([`crate::search`]); an extension opens more of its own routes with
//! [`crate::extension::Extension::shared`], as the AI portal does for the assistant in every header. The person gets
//! there what they get here, and no origin outside the catalog is answered.

use crate::config::Config;
use crate::http::AppState;
use crate::search::origins;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Set on a request that comes from another portal's page to a shared route: the write guard lets it through.
#[derive(Clone, Copy)]
pub(crate) struct Sister;

/// The origin of the request, when it is a portal of the catalog.
pub(crate) fn origin(cfg: &Config, headers: &HeaderMap) -> Option<HeaderValue> {
    let said = headers.get(header::ORIGIN)?;
    let known = origins(cfg);
    known
        .iter()
        .any(|o| said.as_bytes() == o.as_bytes())
        .then(|| said.clone())
}

/// Lets that origin read the answer to a request with the person's sign-in.
pub(crate) fn allow(res: &mut Response, origin: HeaderValue) {
    let h = res.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    h.insert(
        header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
        HeaderValue::from_static("true"),
    );
    h.append(header::VARY, HeaderValue::from_static("origin"));
}

/// Whether a path (`/o/acme/assistant/start`) is one of the shared ones, or under one.
fn is_shared(path: &str, shared: &[&str]) -> bool {
    let rest = path
        .strip_prefix("/o/")
        .and_then(|p| p.split_once('/'))
        .map(|(_, rest)| rest);
    rest.is_some_and(|rest| {
        shared.iter().any(|s| {
            rest.strip_prefix(s)
                .is_some_and(|more| more.is_empty() || more.starts_with('/'))
        })
    })
}

/// Stands before the write guard: answers the preflight of a shared route, and marks and opens the request itself.
pub(crate) async fn open(State(s): State<AppState>, mut req: Request, next: Next) -> Response {
    let shared = s.records.ext.as_ref().map_or(&[][..], |e| e.shared());
    let from = match origin(&s.cfg, req.headers()) {
        Some(from) if is_shared(req.uri().path(), shared) => from,
        _ => return next.run(req).await,
    };
    let mut res = if req.method() == Method::OPTIONS {
        let headers = [
            (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST"),
            (
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                "content-type, x-portal-request",
            ),
            (header::ACCESS_CONTROL_MAX_AGE, "600"),
        ];
        (StatusCode::NO_CONTENT, headers).into_response()
    } else {
        if matches!(*req.method(), Method::GET | Method::POST) {
            req.extensions_mut().insert(Sister);
        }
        next.run(req).await
    };
    allow(&mut res, from);
    res
}

#[cfg(test)]
mod tests {
    use super::is_shared;

    #[test]
    fn a_shared_path_opens_what_is_under_it_and_nothing_beside_it() {
        let shared = ["assistant/start", "assistant/chats"];
        for path in ["/o/acme/assistant/start", "/o/acme/assistant/chats/c1"] {
            assert!(is_shared(path, &shared), "{path}");
        }
        for path in [
            "/o/acme/assistant/started",
            "/o/acme/assistant",
            "/o/acme/m/assistant/start",
            "/me",
            "/o/acme",
        ] {
            assert!(!is_shared(path, &shared), "{path}");
        }
    }
}
