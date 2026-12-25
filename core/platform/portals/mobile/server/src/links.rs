//! Links that open an app: the two files Android and Apple ask an address for before a link of it opens an app of that
//! business. The business hands them out on its own address (`linkHost`), from here or as a copy: then nobody can claim the
//! address of somebody else, whatever they write in their app's settings. Until all a file needs is known, there is none.

use crate::kit::{Get, missing};
use crate::public::app_of;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use portal_engine::customer::open;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use serde_json::{Value, json};

const ASKED: (&str, Limit) = ("mobile.links", Limit::per_minute(60, 6000));
/// The part of the address that belongs to the app; the app's own files say the same (`core/platform/mobile`, `src/links`).
const PATH: &str = "/app/*";

pub fn router() -> Router<AppState> {
    let at = |file: &str| format!("/public/mobile/{{org}}/apps/{{code}}/{file}");
    Router::new()
        .route(&at("assetlinks.json"), get(android))
        .route(&at("apple-app-site-association"), get(apple))
}

/// What the links of one app alone start with: `dashapp-acme-x1://orders`.
pub fn scheme(org: &str, app: &impl Get) -> String {
    format!("dashapp-{org}-{}", app.s("code")).to_lowercase()
}

/// The app of an address, with the fields a file needs, all of them filled in.
fn filled<'a, const N: usize>(app: &'a impl Get, keys: [&str; N]) -> ApiResult<[&'a str; N]> {
    let values = keys.map(|k| app.s(k).trim());
    if app.s("linkHost").is_empty() || values.contains(&"") {
        return Err(missing("This file"));
    }
    Ok(values)
}

/// As both ask for it: JSON, whatever the file's name says.
fn file(body: Value) -> Response {
    (
        [(header::CACHE_CONTROL, "public, max-age=3600")],
        Json(body),
    )
        .into_response()
}

async fn android(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, code)): Path<(String, String)>,
) -> ApiResult<Response> {
    open(&st, &h, &org, ASKED).await?;
    let app = app_of(&st.records, &org, &code).await?;
    let [id, certs] = filled(&app, ["androidId", "androidCert"])?;
    let certs: Vec<String> = certs
        .split(',')
        .map(|c| c.trim().to_uppercase())
        .filter(|c| !c.is_empty())
        .collect();
    Ok(file(json!([{
        "relation": ["delegate_permission/common.handle_all_urls"],
        "target": { "namespace": "android_app", "package_name": id, "sha256_cert_fingerprints": certs },
    }])))
}

async fn apple(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, code)): Path<(String, String)>,
) -> ApiResult<Response> {
    open(&st, &h, &org, ASKED).await?;
    let app = app_of(&st.records, &org, &code).await?;
    let [id, team] = filled(&app, ["iosId", "iosTeam"])?;
    Ok(file(json!({
        "applinks": { "details": [{ "appIDs": [format!("{team}.{id}")], "components": [{ "/": PATH }] }] },
    })))
}
