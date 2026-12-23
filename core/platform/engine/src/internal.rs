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

use crate::auth::User;
use crate::catalog::catalog;
use crate::error::{ApiError, ApiResult};
use crate::http::AppState;
use crate::tenancy::{self, OrgAccess};
use axum::http::{HeaderMap, StatusCode};

pub const SERVICE: &str = "x-internal-service";
pub const ACTOR: &str = "x-internal-actor";
/// The token of [`crate::config::Config::for_tests`], for tests of internal calls.
#[cfg(any(test, feature = "testing"))]
pub const TEST_TOKEN: &str = "internal-token-of-the-tests-0123456789";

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
}
