//! Sign-in: the super-admin's `dashapp_sso` cookie, an Ed25519 JWT checked with the public key (README "Sign-in").

use axum::http::HeaderMap;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use serde::Deserialize;
use std::sync::Arc;

use crate::revoked::{Revoked, SignIn};

pub const COOKIE: &str = "dashapp_sso";
pub const ISSUER: &str = "app.dashapp.cloud";
pub const AUDIENCE: &str = "dashapp-portals";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub email: String,
    pub name: String,
    pub admin: bool,
}

#[derive(Deserialize)]
struct Claims {
    /// The account's id.
    sub: String,
    email: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    adm: bool,
    /// When the token was made; without it the token is older than any sign-out.
    #[serde(default)]
    iat: i64,
    /// The sign-in at the super-admin it belongs to.
    #[serde(default)]
    sid: Option<String>,
    /// How the person reads dates and times, when they chose it in their profile.
    #[serde(default)]
    dfm: Option<String>,
    #[serde(default)]
    tfm: Option<String>,
}

/// The date and time patterns a person chose for themselves (`dd/MM/yyyy`, `HH:mm`): they beat the organization's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Formats {
    pub date: Option<String>,
    pub time: Option<String>,
}

pub enum Auth {
    Sso {
        key: Box<DecodingKey>,
        validation: Box<Validation>,
        /// Who was signed out since.
        revoked: Arc<Revoked>,
    },
    Dev(User),
}

impl Auth {
    pub fn sso(pem: &[u8]) -> Result<Self, String> {
        Self::sso_unless(pem, Arc::default())
    }

    /// [`Auth::sso`] that refuses the sign-ins in `revoked`.
    pub fn sso_unless(pem: &[u8], revoked: Arc<Revoked>) -> Result<Self, String> {
        let key = DecodingKey::from_ed_pem(pem).map_err(|e| format!("SSO public key: {e}"))?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.set_issuer(&[ISSUER]);
        validation.set_audience(&[AUDIENCE]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.leeway = 30;
        Ok(Self::Sso {
            key: Box::new(key),
            validation: Box::new(validation),
            revoked,
        })
    }

    pub fn dev(email: &str) -> Self {
        Self::Dev(User {
            email: email.to_owned(),
            name: "Developer".into(),
            admin: true,
        })
    }

    /// How the person of a sign-in that [`Self::user`] took reads dates and times.
    pub fn formats(&self, headers: &HeaderMap) -> Formats {
        let Self::Sso {
            key, validation, ..
        } = self
        else {
            return Formats::default();
        };
        let claims = cookie(headers, COOKIE)
            .or_else(|| bearer(headers))
            .and_then(|token| decode::<Claims>(token, key, validation).ok())
            .map(|t| t.claims);
        claims.map_or_else(Formats::default, |c| Formats {
            date: c.dfm.filter(|f| !f.is_empty()),
            time: c.tfm.filter(|f| !f.is_empty()),
        })
    }

    /// The signed-in person, if the request carries a valid sign-in.
    pub fn user(&self, headers: &HeaderMap) -> Option<User> {
        match self {
            Self::Dev(u) => Some(u.clone()),
            Self::Sso {
                key,
                validation,
                revoked,
            } => {
                // Browsers send the cookie; the Kotlin app sends the same token as a bearer token.
                let token = cookie(headers, COOKIE).or_else(|| bearer(headers))?;
                let claims = decode::<Claims>(token, key, validation).ok()?.claims;
                let email = claims.email.trim().to_lowercase();
                let sign_in = SignIn {
                    user: &claims.sub,
                    email: &email,
                    session: claims.sid.as_deref(),
                    made: claims.iat,
                };
                if revoked.ended(sign_in) {
                    return None;
                }
                crate::values::is_email(&email).then(|| User {
                    name: if claims.name.trim().is_empty() {
                        email.clone()
                    } else {
                        claims.name.trim().to_owned()
                    },
                    email,
                    admin: claims.adm,
                })
            }
        }
    }
}

/// The token of an `Authorization: Bearer <token>` header (the Kotlin app's sign-in).
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// The value of one cookie from the `Cookie` headers.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.trim())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use serde_json::json;

    pub use crate::testing::{PUBLIC, token};

    fn headers(token: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(
            "cookie",
            HeaderValue::from_str(&format!("a=b; {COOKIE}={token}; c=d")).unwrap(),
        );
        h
    }

    fn claims(extra: serde_json::Value) -> serde_json::Value {
        let now = jsonwebtoken::get_current_timestamp();
        let mut c = json!({ "sub": "u1", "email": "Asha@Acme.com", "name": "Asha", "iss": ISSUER, "aud": AUDIENCE, "iat": now, "exp": now + 600 });
        c.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        c
    }

    #[test]
    fn accepts_a_valid_token() {
        let auth = Auth::sso(PUBLIC.as_bytes()).unwrap();
        let user = auth
            .user(&headers(&token(claims(json!({ "adm": true })))))
            .unwrap();
        assert_eq!(
            user,
            User {
                email: "asha@acme.com".into(),
                name: "Asha".into(),
                admin: true
            }
        );
    }

    #[test]
    fn refuses_bad_tokens() {
        let auth = Auth::sso(PUBLIC.as_bytes()).unwrap();
        let now = jsonwebtoken::get_current_timestamp();
        for bad in [
            claims(json!({ "exp": now - 120 })),
            claims(json!({ "aud": "other" })),
            claims(json!({ "iss": "evil.example" })),
            claims(json!({ "email": "not-an-email" })),
        ] {
            assert!(auth.user(&headers(&token(bad))).is_none());
        }
        assert!(auth.user(&headers("garbage")).is_none());
        assert!(auth.user(&HeaderMap::new()).is_none());
        assert!(Auth::sso(b"not a key").is_err());
    }

    /// A token signed by the super-admin (core/portal/server/platform/platform.test.ts pins the same string).
    #[test]
    fn accepts_the_super_admins_token() {
        const PINNED: &str = "eyJhbGciOiJFZERTQSIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJhcHAuZGFzaGFwcC5jbG91ZCIsImF1ZCI6ImRhc2hhcHAtcG9ydGFscyIsInN1YiI6InUxIiwiZW1haWwiOiJhc2hhQGFjbWUuY29tIiwibmFtZSI6IkFzaGEiLCJhZG0iOmZhbHNlLCJpYXQiOjQxMDI0MDE2MDAsImV4cCI6NDEwMjQ0NDgwMH0.oOodW9b5v-E-2HMEh-1VI8sph56asrmn-oTOcBW0iQXcJqgcI5sIwNZ4zmqTbluiDVLdWrp7P8ArxSdP_EQECw";
        let auth = Auth::sso(PUBLIC.as_bytes()).unwrap();
        let user = auth.user(&headers(PINNED)).unwrap();
        assert_eq!(
            user,
            User {
                email: "asha@acme.com".into(),
                name: "Asha".into(),
                admin: false
            }
        );
    }

    #[test]
    fn accepts_a_bearer_token_and_prefers_the_cookie() {
        let auth = Auth::sso(PUBLIC.as_bytes()).unwrap();
        let mut h = HeaderMap::new();
        let t = token(claims(json!({})));
        h.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {t}")).unwrap(),
        );
        assert_eq!(auth.user(&h).unwrap().email, "asha@acme.com");
        h.insert("authorization", HeaderValue::from_static("Bearer "));
        assert!(auth.user(&h).is_none());
        h.insert("authorization", HeaderValue::from_static("Basic abc"));
        assert!(auth.user(&h).is_none());
        h.insert("authorization", HeaderValue::from_static("Bearer garbage"));
        assert!(auth.user(&h).is_none());
        let mut both = headers(&token(claims(json!({ "email": "cookie@acme.com" }))));
        both.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {t}")).unwrap(),
        );
        assert_eq!(auth.user(&both).unwrap().email, "cookie@acme.com");
    }

    #[test]
    fn dev_sign_in_is_an_admin() {
        assert!(
            Auth::dev("dev@localhost")
                .user(&HeaderMap::new())
                .unwrap()
                .admin
        );
    }
}
