//! Settings from the environment (see the README and `deploy/`).

use crate::catalog::catalog;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::OnceLock;

static APP_URL_PATTERN: OnceLock<String> = OnceLock::new();

/// Remembers how other portals are addressed (`Config::app_url_pattern`), for links made outside a request.
pub fn remember_app_urls(pattern: &str) {
    let _ = APP_URL_PATTERN.set(pattern.to_owned());
}

/// Address of portal `id` from the remembered pattern (production's `https://{id}.dashapp.cloud` until set).
pub fn portal_url(id: &str) -> String {
    let pattern = APP_URL_PATTERN
        .get()
        .cloned()
        .unwrap_or_else(|| format!("https://{{id}}.{}", catalog().domain));
    let port = catalog().app(id).map_or(0, |a| a.port);
    pattern
        .replace("{id}", id)
        .replace("{port}", &port.to_string())
}

#[derive(Debug, Clone)]
pub struct Config {
    pub portal: String,
    pub bind: SocketAddr,
    pub mongodb_uri: String,
    pub mongodb_db: String,
    /// `amqp://user:pass@rabbitmq:5672/%2f`. Without it, events are off.
    pub amqp_url: Option<String>,
    /// `redis://redis:6379/0`: keeps answers to expensive reads for a minute. Without it nothing is kept.
    pub redis_url: Option<String>,
    /// PEM of the super-admin's Ed25519 public key. Required unless `dev_user` is set.
    pub sso_public_key: Option<Vec<u8>>,
    /// `https://crm.dashapp.cloud`: writes must come from this origin.
    pub public_origin: String,
    /// `https://{id}.dashapp.cloud` or `http://localhost:{port}`: other portals' addresses.
    pub app_url_pattern: String,
    pub superadmin_url: String,
    pub website_url: String,
    /// The operator's bearer token for `/mcp`: every organization, as `mcp@<portal>`. People's AI apps do not use it.
    pub mcp_token: Option<String>,
    /// The secret the platform's own services prove themselves with on internal calls ([`crate::internal`]).
    pub internal_token: Option<String>,
    /// This portal's own secret for calls about its records on behalf of an app with a key
    /// ([`crate::internal::records_token`]). It opens no other portal.
    pub records_token: Option<String>,
    /// This portal's own secret for the AI portal's look at its pictures ([`crate::file_checks`]).
    pub files_token: Option<String>,
    /// This portal's own secret for asking the Employee portal about a person's notices ([`crate::bell`]).
    pub notices_token: Option<String>,
    /// Where the Employee portal is on the private network.
    pub notices_url: String,
    pub static_dir: PathBuf,
    /// Development sign-in: every request is this platform admin (`PORTAL_DEV=1`).
    pub dev_user: Option<String>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env(portal: &str) -> Result<Self, String> {
        let app = catalog()
            .app(portal)
            .ok_or_else(|| format!("{portal} is not in catalog/apps.json"))?;
        let domain = &catalog().domain;
        let port: u16 = match var("PORT") {
            Some(p) => p.parse().map_err(|_| "PORT must be a number".to_owned())?,
            None => 8080,
        };
        let dev = var("PORTAL_DEV").is_some_and(|v| v == "1" || v == "true");
        let public_origin = var("PUBLIC_ORIGIN").unwrap_or_else(|| {
            if dev {
                format!("http://localhost:{}", app.port)
            } else {
                format!("https://{portal}.{domain}")
            }
        });
        if dev && public_origin.starts_with("https://") {
            return Err("PORTAL_DEV is for local development only; it is refused with an https PUBLIC_ORIGIN".into());
        }
        let sso_public_key = match (var("SSO_PUBLIC_KEY_FILE"), var("SSO_PUBLIC_KEY")) {
            (Some(path), _) => {
                Some(std::fs::read(&path).map_err(|e| format!("reading {path}: {e}"))?)
            }
            (None, Some(pem)) => Some(pem.replace("\\n", "\n").into_bytes()),
            (None, None) => None,
        };
        if sso_public_key.is_none() && !dev {
            return Err("SSO_PUBLIC_KEY_FILE (or SSO_PUBLIC_KEY) is required".into());
        }
        Ok(Self {
            portal: portal.to_owned(),
            bind: SocketAddr::from(([0, 0, 0, 0], port)),
            mongodb_uri: var("MONGODB_URI").ok_or("MONGODB_URI is required")?,
            mongodb_db: var("MONGODB_DB").unwrap_or_else(|| format!("portal_{portal}")),
            amqp_url: var("AMQP_URL"),
            redis_url: var("REDIS_URL"),
            sso_public_key,
            public_origin: public_origin.trim_end_matches('/').to_owned(),
            app_url_pattern: var("APP_URL_PATTERN").unwrap_or_else(|| {
                if dev {
                    "http://localhost:{port}".into()
                } else {
                    format!("https://{{id}}.{domain}")
                }
            }),
            superadmin_url: var("SUPERADMIN_URL")
                .unwrap_or_else(|| format!("https://{}", catalog().superadmin.host))
                .trim_end_matches('/')
                .to_owned(),
            website_url: var("WEBSITE_URL").unwrap_or_else(|| format!("https://{domain}/")),
            mcp_token: var("MCP_TOKEN").filter(|t| t.len() >= 24),
            internal_token: var("INTERNAL_TOKEN").filter(|t| t.len() >= 24),
            records_token: var("RECORDS_TOKEN").filter(|t| t.len() >= 24),
            files_token: var("FILES_TOKEN").filter(|t| t.len() >= 24),
            notices_token: var("NOTICES_TOKEN").filter(|t| t.len() >= 24),
            notices_url: crate::internal::address(crate::bell::HOME),
            static_dir: PathBuf::from(var("STATIC_DIR").unwrap_or_else(|| "web/dist".into())),
            dev_user: dev.then(|| {
                var("DEV_USER")
                    .unwrap_or_else(|| "dev@localhost".into())
                    .to_lowercase()
            }),
        })
    }

    /// Address of another portal (or this one) from `app_url_pattern`.
    pub fn app_url(&self, id: &str) -> String {
        let port = catalog().app(id).map_or(0, |a| a.port);
        self.app_url_pattern
            .replace("{id}", id)
            .replace("{port}", &port.to_string())
    }

    /// The host part of `public_origin`, for the MCP host check.
    pub fn public_host(&self) -> String {
        url::Url::parse(&self.public_origin)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| "localhost".into())
    }

    /// A configuration for tests: development sign-in, no events, no MCP.
    #[cfg(any(test, feature = "testing"))]
    pub fn for_tests(portal: &str, mongodb_uri: &str, db: &str) -> Self {
        Self {
            portal: portal.into(),
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            mongodb_uri: mongodb_uri.into(),
            mongodb_db: db.into(),
            amqp_url: None,
            redis_url: None,
            sso_public_key: None,
            public_origin: "http://localhost:9105".into(),
            app_url_pattern: "http://localhost:{port}".into(),
            superadmin_url: "http://localhost:4800".into(),
            website_url: "https://dashapp.cloud/".into(),
            mcp_token: None,
            internal_token: Some(crate::internal::TEST_TOKEN.into()),
            records_token: Some(crate::internal::records_token(
                crate::internal::TEST_TOKEN,
                portal,
            )),
            files_token: Some(crate::internal::records_token(
                crate::file_checks::TEST_KEY,
                portal,
            )),
            notices_token: Some(crate::internal::records_token(
                crate::bell::TEST_KEY,
                portal,
            )),
            // Nobody answers there; a test that needs the Employee portal gives another address.
            notices_url: "http://127.0.0.1:9".into(),
            static_dir: PathBuf::from("missing-web"),
            dev_user: Some("dev@localhost".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_app_urls() {
        let mut c = Config::for_tests("crm", "mongodb://x", "t");
        assert_eq!(c.app_url("hr"), "http://localhost:9114");
        c.app_url_pattern = "https://{id}.dashapp.cloud".into();
        assert_eq!(c.app_url("hr"), "https://hr.dashapp.cloud");
        assert_eq!(c.public_host(), "localhost");
    }
}
