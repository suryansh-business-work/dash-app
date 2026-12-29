//! Routes anyone may open without signing in: the short-link redirect and the pictures of pop-ups.

use crate::api_links::policy;
use crate::common::{CLICKS, SETTINGS};
use crate::links::{self, Click, Utm};
use crate::util::{instant, now_ms, text};
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Router, routing::get};
use futures::AsyncReadExt;
use mongodb::Database;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/r/{org}/{code}", get(redirect))
        .route("/p/{org}/popups/{id}/image", get(popup_image))
}

/// The portal's signing key (for unsubscribe links), made on first use.
pub async fn signing_key(db: &Database) -> ApiResult<Vec<u8>> {
    let coll = db.collection::<Document>(SETTINGS);
    if let Some(d) = coll.find_one(doc! { "_id": "signing" }).await?
        && let Ok(k) = d.get_str("key")
        && let Ok(bytes) = hex::decode(k)
    {
        return Ok(bytes);
    }
    let fresh: Vec<u8> = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()]
        .iter()
        .flat_map(|u| *u.as_bytes())
        .collect();
    // Two first uses at once: the insert that loses reads the winner's key.
    let _ = coll
        .insert_one(doc! { "_id": "signing", "key": hex::encode(&fresh) })
        .await;
    let d = coll
        .find_one(doc! { "_id": "signing" })
        .await?
        .ok_or_else(|| ApiError::internal(&"no signing key"))?;
    hex::decode(d.get_str("key").unwrap_or_default()).map_err(|e| ApiError::internal(&e))
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// A plain page for people who are not signed in.
pub fn page(status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>{t}</title><style>body{{font-family:system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1rem;color:#1f2937;line-height:1.5}}a.button{{display:inline-block;margin:.25rem .5rem .25rem 0;padding:.5rem 1rem;border-radius:.5rem;background:#1f2937;color:#fff;text-decoration:none}}</style></head><body><h1>{t}</h1>{body}</body></html>",
        t = escape(title)
    );
    (status, Html(html)).into_response()
}

pub fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// The visitor's address, from the proxy in front of the portal (`X-Real-IP`, which nginx sets, before the
/// client-supplied `X-Forwarded-For`).
pub fn client_ip(headers: &HeaderMap) -> Option<String> {
    portal_engine::ratelimit::client_ip(headers)
}

/// The address, hashed with the organization's salt (never stored as is).
pub fn ip_hash(salt: &str, ip: &str) -> String {
    hex::encode(Sha256::digest(format!("{salt}:{ip}").as_bytes()))
}

pub async fn link_by_code(
    records: &Records,
    org: &str,
    code: &str,
) -> ApiResult<Option<RecordView>> {
    let d = records
        .coll("links")
        .find_one(doc! { "orgId": org, "values.code": code, "deletedAt": Bson::Null })
        .await?;
    Ok(d.as_ref().map(RecordView::from_doc))
}

fn utm_of(link: &RecordView) -> Utm {
    Utm {
        source: text(&link.values, "utmSource").unwrap_or_default(),
        medium: text(&link.values, "utmMedium").unwrap_or_default(),
        campaign: text(&link.values, "utmCampaign"),
    }
}

/// A link preview for the crawlers of chat apps and social networks; people are sent on at once.
fn card(link: &RecordView, to: &str) -> Response {
    let v = &link.values;
    let title = text(v, "previewTitle")
        .or_else(|| text(v, "label"))
        .unwrap_or_default();
    let mut meta = format!(
        "<meta property=\"og:title\" content=\"{}\"><meta property=\"og:url\" content=\"{}\">",
        escape(&title),
        escape(to)
    );
    if let Some(d) = text(v, "previewDescription") {
        meta.push_str(&format!(
            "<meta property=\"og:description\" content=\"{}\">",
            escape(&d)
        ));
    }
    if let Some(i) = text(v, "previewImage") {
        meta.push_str(&format!("<meta property=\"og:image\" content=\"{}\"><meta name=\"twitter:card\" content=\"summary_large_image\">", escape(&i)));
    }
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{t}</title>{meta}<meta http-equiv=\"refresh\" content=\"0;url={u}\"></head><body><a href=\"{u}\">{t}</a></body></html>",
        t = escape(&title),
        u = escape(to)
    );
    Html(html).into_response()
}

/// Sends a visitor on to the link's destination and counts the click. Crawlers get the preview card and are not
/// counted; a retired or unknown link says so.
async fn redirect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, code)): Path<(String, String)>,
) -> ApiResult<Response> {
    let records = &state.records;
    let gone = || {
        page(
            StatusCode::NOT_FOUND,
            "Link not found",
            "<p>This link does not exist or is no longer active.</p>",
        )
    };
    let Some(link) = link_by_code(records, &org, code.trim()).await? else {
        return Ok(gone());
    };
    let destination = text(&link.values, "destination").unwrap_or_default();
    if link.values.get("active") == Some(&Value::Bool(false))
        || url::Url::parse(&destination).is_err()
    {
        return Ok(gone());
    }
    let external = text(&link.values, "kind").as_deref() == Some("external");
    let utm = utm_of(&link);
    let ua = header_str(&headers, "user-agent").unwrap_or_default();
    let agent = links::parse_agent(ua);
    if agent.device == "bot" {
        let to = links::tagged(&destination, &utm, &code, None, external);
        let has_card = ["previewTitle", "previewDescription", "previewImage"]
            .iter()
            .any(|k| text(&link.values, k).is_some());
        return Ok(if has_card {
            card(&link, &to)
        } else {
            Redirect::to(&to).into_response()
        });
    }
    let pol = policy(records, &org).await?;
    let click_id = uuid::Uuid::new_v4().simple().to_string();
    let referrer = header_str(&headers, "referer");
    let mut click = Click {
        at: now_ms(),
        platform: links::platform(referrer, &agent.browser),
        referrer_host: referrer
            .and_then(|r| url::Url::parse(r).ok())
            .and_then(|u| {
                u.host_str()
                    .map(|h| h.trim_start_matches("www.").to_lowercase())
            }),
        device: agent.device.to_owned(),
        os: agent.os,
        browser: agent.browser,
        country: header_str(&headers, "cf-ipcountry")
            .or_else(|| header_str(&headers, "x-country"))
            .map(str::to_uppercase)
            .filter(|c| c != "XX"),
        city: header_str(&headers, "cf-ipcity")
            .or_else(|| header_str(&headers, "x-city"))
            .map(str::to_owned),
        ip_hash: client_ip(&headers).map(|ip| ip_hash(&pol.salt, &ip)),
        consent: None,
    };
    if pol.honour
        && let Some(signal) =
            links::consent_signal(header_str(&headers, "sec-gpc"), header_str(&headers, "dnt"))
    {
        click.consent = Some(signal.to_owned());
        click.minimise();
    }
    record_click(records, &org, &link.id, &click_id, &click).await?;
    let to = links::tagged(&destination, &utm, &code, Some(&click_id), external);
    Ok(Redirect::to(&to).into_response())
}

/// Stores a click and adds it to the link's counters.
pub async fn record_click(
    records: &Records,
    org: &str,
    link: &str,
    id: &str,
    c: &Click,
) -> ApiResult<()> {
    let o = |v: &Option<String>| v.as_ref().map_or(Bson::Null, |s| Bson::String(s.clone()));
    records
        .db
        .collection::<Document>(CLICKS)
        .insert_one(doc! {
            "_id": id, "orgId": org, "link": link, "at": c.at, "platform": &c.platform, "referrerHost": o(&c.referrer_host),
            "device": &c.device, "os": &c.os, "browser": &c.browser, "country": o(&c.country), "city": o(&c.city),
            "ipHash": o(&c.ip_hash), "consent": o(&c.consent),
        })
        .await?;
    let at = instant(c.at);
    let coll = records.coll("links");
    coll.update_one(
        doc! { "_id": link, "orgId": org },
        doc! { "$inc": { "values.clicks": 1_i64, "version": 1_i64 }, "$set": { "values.lastClickAt": &at, "updatedAt": mongodb::bson::DateTime::now() } },
    )
    .await?;
    coll.update_one(
        doc! { "_id": link, "orgId": org, "$or": [ { "values.firstClickAt": Bson::Null }, { "values.firstClickAt": { "$exists": false } } ] },
        doc! { "$set": { "values.firstClickAt": &at } },
    )
    .await?;
    crate::click_news::note(records, org, link).await
}

pub fn visitor_key(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|v| {
            (1..=100).contains(&v.len())
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .map(str::to_owned)
}

/// The picture of a pop-up or in-app message, for apps that are not signed in.
/// Pictures of pop-ups, per client address and per organization (a minute).
const PICTURES: portal_engine::ratelimit::Limit =
    portal_engine::ratelimit::Limit::per_minute(120, 12_000);

async fn popup_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    state.limiter.check(
        "marketing-popup-image",
        client_ip(&headers).as_deref(),
        &org,
        PICTURES,
    )?;
    let missing = || ApiError::not_found("This picture does not exist.");
    let n = crate::common::live(&state.records, &org, "notifications", &id)
        .await
        .map_err(|_| missing())?;
    let kind = text(&n.values, "kind").unwrap_or_default();
    if kind == "push" {
        return Err(missing());
    }
    serve_file(&state.records.db, &org, n.values.get("image"))
        .await?
        .ok_or_else(missing)
}

/// The bytes of a record's picture, when it is stored here.
pub async fn serve_file(
    db: &Database,
    org: &str,
    file: Option<&Value>,
) -> ApiResult<Option<Response>> {
    let Some(file_id) = file
        .and_then(|i| i.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    let Some(meta) = files::lookup(db, org, std::slice::from_ref(&file_id))
        .await?
        .remove(&file_id)
        .filter(|m| m.mime.starts_with("image/") || m.mime == "application/pdf")
    else {
        return Ok(None);
    };
    let mut reader = files::bucket(db)
        .open_download_stream(Bson::String(file_id))
        .await?;
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    let mut res = Body::from(Bytes::from(bytes)).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&meta.mime)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // A document is saved, never shown as a page of this origin.
    if meta.mime == "application/pdf" {
        h.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
    }
    Ok(Some(res))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_an_address_with_the_salt() {
        let a = ip_hash("salt-a", "203.0.113.7");
        assert_eq!(a.len(), 64);
        assert_eq!(a, ip_hash("salt-a", "203.0.113.7"));
        assert_ne!(a, ip_hash("salt-b", "203.0.113.7"));
    }

    #[test]
    fn escapes_html() {
        assert_eq!(
            escape("<a href=\"x\">&'</a>"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn takes_only_plain_visitor_keys() {
        assert_eq!(visitor_key(Some(" abc-1_2 ")), Some("abc-1_2".into()));
        assert_eq!(visitor_key(Some("a b")), None);
        assert_eq!(visitor_key(Some("")), None);
        assert_eq!(visitor_key(None), None);
    }
}
