//! Files of the Uploads library in a post. Their addresses open only for people who are signed in, so when a post goes
//! out ([`open`], at the moment it is queued) each is replaced by one the networks can fetch for a week, which Uploads
//! gives inside the platform (`POST /api/internal/posting-address/{org}`). Addresses of anything else stay as they are.

use crate::planner;
use crate::util::text;
use axum::http::StatusCode;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::internal::{ACTOR, SERVICE, address};
use serde_json::{Map, Value, json};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);
/// Whom Uploads is told, when nobody pressed anything: a scheduled post.
const NOBODY: &str = "system@dashapp.cloud";

/// Is this a file of the organization's library, or the address a post went out with before?
fn ours(url: &str, org: &str) -> bool {
    url.strip_prefix(&portal_url("uploads")).is_some_and(|p| {
        p.starts_with(&format!("/api/o/{org}/library/files/"))
            || p.starts_with("/api/posted-files/")
    })
}

/// Where Uploads is, and the secret of the platform's own services.
struct Uploads {
    at: String,
    token: String,
}

fn refused(why: impl std::fmt::Display) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        format!("The picture or video could not be made ready for the network: {why}"),
    )
}

impl Uploads {
    fn from_env() -> ApiResult<Self> {
        let token = std::env::var("INTERNAL_TOKEN").unwrap_or_default();
        if token.is_empty() {
            return Err(refused("this portal has no way to Uploads."));
        }
        Ok(Self {
            at: address("uploads"),
            token,
        })
    }

    async fn ask(&self, org: &str, url: &str, by: &str) -> ApiResult<String> {
        let actor = if portal_engine::values::is_email(by) {
            by
        } else {
            NOBODY
        };
        let client = reqwest::Client::builder().no_proxy().timeout(WAIT).build();
        let res = client
            .map_err(refused)?
            .post(format!("{}/api/internal/posting-address/{org}", self.at))
            .bearer_auth(&self.token)
            .header(SERVICE, "marketing")
            // Every write of a portal asks for it (`http::write_guard`).
            .header("x-portal-request", "1")
            .header(ACTOR, actor)
            .header("content-type", "application/json")
            .body(json!({ "url": url }).to_string())
            .send()
            .await
            .map_err(|_| refused("Uploads did not answer. Try again."))?;
        let ok = res.status().is_success();
        let said = res.text().await.unwrap_or_default();
        let said: Value = serde_json::from_str(&said).unwrap_or_default();
        match said["url"].as_str().filter(|_| ok) {
            Some(u) => Ok(u.to_owned()),
            None => Err(refused(
                said["error"].as_str().unwrap_or("Uploads refused it."),
            )),
        }
    }
}

async fn swap(
    values: &mut Map<String, Value>,
    org: &str,
    by: &str,
    uploads: impl FnOnce() -> ApiResult<Uploads>,
) -> ApiResult<()> {
    if !planner::media(values).iter().any(|m| ours(m, org)) {
        return Ok(());
    }
    let uploads = uploads()?;
    for key in ["mediaUrl", "mediaUrls"] {
        let Some(had) = text(values, key) else {
            continue;
        };
        let mut lines = Vec::new();
        for line in had.lines().map(str::trim) {
            lines.push(if ours(line, org) {
                uploads.ask(org, line, by).await?
            } else {
                line.to_owned()
            });
        }
        values.insert(key.into(), json!(lines.join("\n")));
    }
    Ok(())
}

/// Makes the library's files in a post that is queued ready for its network. A post in any other state stays as it is.
pub async fn open(values: &mut Map<String, Value>, org: &str, by: &str) -> ApiResult<()> {
    if text(values, "status").as_deref() != Some("queued") {
        return Ok(());
    }
    swap(values, org, by, Uploads::from_env).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Path;
    use axum::http::HeaderMap;
    use axum::routing::post;
    use axum::{Json, Router};

    /// Uploads as this portal sees it: it knows one file.
    async fn stand_in() -> Uploads {
        let answer = |Path(org): Path<String>, h: HeaderMap, Json(b): Json<Value>| async move {
            assert_eq!(h["authorization"], "Bearer secret");
            assert_eq!(
                h["x-portal-request"], "1",
                "Uploads refuses a write without it"
            );
            assert_eq!(
                (&h[SERVICE], &h[ACTOR]),
                (&"marketing".parse().unwrap(), &NOBODY.parse().unwrap())
            );
            if org == "acme" && b["url"].as_str().unwrap().contains("/f1/") {
                (
                    StatusCode::OK,
                    Json(
                        json!({ "url": "https://uploads.dashapp.cloud/api/posted-files/p1/reel.mp4" }),
                    ),
                )
            } else {
                (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": "This file is gone." })),
                )
            }
        };
        let app = Router::new().route("/api/internal/posting-address/{org}", post(answer));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Uploads {
            at,
            token: "secret".into(),
        }
    }

    fn library(file: &str) -> String {
        format!(
            "{}/api/o/acme/library/files/{file}/content",
            portal_url("uploads")
        )
    }

    fn values(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[tokio::test]
    async fn the_librarys_files_get_an_address_and_others_stay() {
        let uploads = stand_in().await;
        let mut v = values(
            json!({ "mediaUrl": library("f1"), "mediaUrls": format!("https://cdn.example/a.jpg\n{}", library("f1")) }),
        );
        swap(&mut v, "acme", "system@marketing", || Ok(uploads))
            .await
            .unwrap();
        let made = "https://uploads.dashapp.cloud/api/posted-files/p1/reel.mp4";
        assert_eq!(v["mediaUrl"], made);
        assert_eq!(v["mediaUrls"], format!("https://cdn.example/a.jpg\n{made}"));

        let uploads = stand_in().await;
        let mut v = values(json!({ "mediaUrl": library("f2") }));
        let e = swap(&mut v, "acme", "x", || Ok(uploads)).await.unwrap_err();
        assert!(e.message.contains("This file is gone."), "{}", e.message);
        assert_eq!(v["mediaUrl"], library("f2"), "nothing changed");
    }

    #[tokio::test]
    async fn a_post_without_them_never_asks() {
        let no = || -> ApiResult<Uploads> { panic!("not asked") };
        for media in [
            Value::Null,
            json!("https://cdn.example/a.jpg"),
            json!("https://uploads.dashapp.cloud.evil.example/api/posted-files/x/a.mp4"),
        ] {
            let mut v = values(json!({ "mediaUrl": media }));
            swap(&mut v, "acme", "x", no).await.unwrap();
        }
        let mut draft = values(json!({ "status": "draft", "mediaUrl": library("f1") }));
        open(&mut draft, "acme", "x").await.unwrap();
        assert_eq!(draft["mediaUrl"], library("f1"));
    }
}
