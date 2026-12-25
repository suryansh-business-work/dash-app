//! Preview links: a page or component as it will look (its draft, or one published version) at an address that can be
//! sent to anyone and stops working by itself. The page is drawn by this server with the site's header, footer,
//! components and design. It runs in a sandbox (a `Content-Security-Policy` without an origin), so a design's script
//! works there but reaches nothing of the portal.

use crate::languages::Languages;
use crate::live as live_blocks;
use crate::public::{self, open_org};
use crate::routes::{design_module, live, member};
use crate::rules::{self, Part, text};
use crate::store::{self, Preview};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::mail::escape;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;
/// A link works for a day unless asked, and for thirty at most.
const HOURS: i64 = 24;
const HOURS_MAX: i64 = 24 * 30;
const VIEW_LIMIT: Limit = Limit::per_minute(60, 600);

pub const CSP: &str = "default-src 'none'; img-src https: http: data:; media-src https:; style-src https: 'unsafe-inline'; \
font-src https: data:; script-src https: 'unsafe-inline'; frame-src https:; connect-src https:; \
sandbox allow-scripts allow-popups allow-forms";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NewPreview {
    pub version: Option<i64>,
    pub hours: Option<i64>,
}

fn view(p: &Preview) -> Value {
    json!({
        "id": p.id, "version": p.version, "createdBy": p.created_by, "createdAt": p.created_at,
        "expiresAt": rules::rfc3339(p.expires_at),
    })
}

/// Makes a link to the draft, or to a published version; its `url` is in this answer only.
pub async fn create(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    asked: &NewPreview,
    by: &str,
) -> ApiResult<Value> {
    live(records, org, module, id, "Not found").await?;
    let hours = asked.hours.unwrap_or(HOURS);
    if !(1..=HOURS_MAX).contains(&hours) {
        let message = "A preview link works for 1 hour to 30 days.".to_owned();
        return Err(ApiError::invalid([("hours".to_owned(), message)].into()));
    }
    if let Some(n) = asked.version {
        kept_version(records, org, module, id, n).await?;
    }
    let token = portal_engine::seal::token(32);
    let p = Preview {
        id: token_hash(&token),
        org: org.into(),
        kind: module.into(),
        owner: id.into(),
        version: asked.version,
        created_by: by.into(),
        created_at: rules::now_rfc3339(),
        expires_at: rules::now_millis() + hours * HOUR,
    };
    store::add_preview(&records.db, &p).await?;
    let mut out = view(&p);
    let base = portal_url("website");
    out["url"] = json!(format!("{base}/api/public/o/{org}/preview/{token}"));
    Ok(out)
}

/// A published version that is still kept.
pub async fn kept_version(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    n: i64,
) -> ApiResult<store::Version> {
    store::version(&records.db, org, module, id, n)
        .await?
        .ok_or_else(|| ApiError::not_found("That version is no longer kept."))
}

pub async fn list(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<Value> {
    live(records, org, module, id, "Not found").await?;
    let items = store::previews(&records.db, org, module, id, rules::now_millis()).await?;
    Ok(json!({ "items": items.iter().map(view).collect::<Vec<_>>() }))
}

/// Stops a link before it expires.
pub async fn stop(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    if !store::remove_preview(&records.db, org, id).await? {
        return Err(ApiError::not_found("This link no longer works."));
    }
    Ok(json!({ "ok": true }))
}

pub async fn make(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
    Json(body): Json<NewPreview>,
) -> ApiResult<Response> {
    let (user, _) = member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    let made = create(&state.records, &org, module, &id, &body, &user.email).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

pub async fn all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    Ok(Json(list(&state.records, &org, module, &id).await?))
}

pub async fn revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(stop(&state.records, &org, &id).await?))
}

fn strip(note: &str) -> String {
    format!(
        "<p style=\"margin:0;padding:10px 16px;background:#111827;color:#ffffff;font:14px/1.4 system-ui,sans-serif\">{}</p>",
        escape(note)
    )
}

/// A composed design as a whole document.
pub struct Document {
    pub title: String,
    /// What this is, in a strip at the top.
    pub note: Option<String>,
    pub part: Part,
    pub head: String,
    pub body_end: String,
    pub stylesheets: Vec<String>,
    /// Like `de-AT`.
    pub language: String,
}

pub fn document(p: &Document) -> String {
    let links: String = p
        .stylesheets
        .iter()
        .map(|u| format!("<link rel=\"stylesheet\" href=\"{}\">", escape(u)))
        .collect();
    // Text inside <style> and <script> ends at its closing tag, so one in the code is written differently.
    let css = p.part.css.replace("</style", "<\\/style");
    let js = p.part.js.replace("</script", "<\\/script");
    format!(
        "<!doctype html><html lang=\"{language}\" dir=\"{direction}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title>{links}<style>{css}</style>{head}</head><body>{note}{html}{end}<script>{js}</script></body></html>",
        language = escape(&p.language),
        direction = crate::languages::direction(&p.language),
        title = escape(&p.title),
        note = p.note.as_deref().map(strip).unwrap_or_default(),
        head = p.head,
        html = p.part.html,
        end = p.body_end,
    )
}

async fn render(records: &Records, org: &str, token: &str) -> ApiResult<String> {
    let gone = || ApiError::not_found("This preview link no longer works. Ask for a new one.");
    open_org(records, org).await.map_err(|_| gone())?;
    let p = store::preview(&records.db, org, &token_hash(token), rules::now_millis())
        .await?
        .ok_or_else(gone)?;
    let record = live(records, org, &p.kind, &p.owner, "")
        .await
        .map_err(|_| gone())?;
    let d = store::load_or_new(&records.db, org, &p.kind, &p.owner).await?;
    let draft = match p.version {
        Some(n) => {
            kept_version(records, org, &p.kind, &p.owner, n)
                .await?
                .draft
        }
        None => d.draft,
    };
    let body = Part {
        html: draft.html,
        css: draft.css,
        js: draft.js,
    };
    let v = &record.values;
    let is_page = p.kind == "pages";
    let site = match text(v, "site") {
        Some(id) => records.get(org, "sites", &id).await?,
        None => None,
    };
    // A component is shown alone.
    let chrome = if is_page {
        public::Chrome::of_page(v)
    } else {
        public::Chrome::default()
    };
    let shown = live_blocks::sample(records, org, site.as_ref(), v).await?;
    let composed =
        public::compose(records, org, site.as_ref(), &body, chrome, shown.as_ref()).await?;
    let (part, s) = composed;
    let title = text(v, if is_page { "title" } else { "name" }).unwrap_or_default();
    let what = p
        .version
        .map_or_else(|| "the draft".to_owned(), |n| format!("version {n}"));
    let mut stylesheets: Vec<String> = rules::google_fonts_href(&s.design.fonts)
        .into_iter()
        .collect();
    stylesheets.extend(s.design.font_urls.clone());
    let language = site.map_or_else(|| "en".into(), |s| Languages::of(&s.values).main);
    Ok(document(&Document {
        language,
        note: Some(format!(
            "Preview: {what} of “{title}”. Visitors do not see this."
        )),
        title,
        part,
        head: format!("{}{}", s.code.head_html, d.head_html),
        body_end: s.code.body_end_html,
        stylesheets,
    }))
}

/// `GET /api/public/o/{org}/preview/{token}`: the page itself, for whoever has the link.
pub async fn show(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, token)): Path<(String, String)>,
) -> Response {
    let ip = client_ip(&headers);
    let allowed = state
        .limiter
        .check("website-preview", ip.as_deref(), &org, VIEW_LIMIT);
    let answer = match allowed {
        Ok(()) => render(&state.records, &org, &token).await,
        Err(e) => Err(e),
    };
    let mut res = match answer {
        Ok(html) => Html(html).into_response(),
        Err(e) => {
            let html = format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Preview</title></head><body style=\"font:16px/1.5 system-ui,sans-serif;padding:24px\"><h1>Preview</h1><p>{}</p></body></html>",
                escape(&e.message)
            );
            (e.status, Html(html)).into_response()
        }
    };
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    h.insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    res
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_preview_document_cannot_be_broken_out_of() {
        let html = document(&Document {
            title: "A <b>".into(),
            note: Some("Preview: \"x\"".into()),
            part: Part {
                html: "<main>Hi</main>".into(),
                css: "a{}</style><i>".into(),
                js: "x('</script>')".into(),
            },
            head: String::new(),
            body_end: String::new(),
            stylesheets: vec!["https://f.co/a?b&c".into()],
            language: "ar".into(),
        });
        assert!(html.contains("<html lang=\"ar\" dir=\"rtl\">"));
        assert!(html.contains("<title>A &lt;b&gt;</title>"));
        assert!(html.contains("a{}<\\/style><i>"));
        assert!(html.contains("<script>x('<\\/script>')</script>"));
        assert!(html.contains("href=\"https://f.co/a?b&amp;c\""));
    }
}
