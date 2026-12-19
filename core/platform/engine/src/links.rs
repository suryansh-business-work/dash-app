//! Public token pages (README "Public token pages"): a link for one record (a survey for a lead) that people open
//! without an account. The link carries a random token; only its SHA-256 is stored, so the full link is shown once,
//! when it is made. A link may be limited to a number of uses and a lifetime, and revoked.
//!
//! The extension declares each kind of page: what the page shows (`view`) and what a submission does
//! (`on_submit`). The engine serves `GET`/`POST /api/t/:token`, checks the token, counts uses and rate limits.
//!
//! ```ignore
//! fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
//!     vec![PublicPage::new("survey", |ctx: PageCtx| async move { Ok(json!({ "questions": questions(&ctx).await? })) })
//!         .on_submit(|ctx, answers| async move { save_answers(&ctx, answers).await })]
//! }
//! let made = records.links().create(&org, NewLink::new("survey", &lead_id, &user.email).max_uses(1)).await?;
//! // made.url: https://crm.dashapp.cloud/s/<token>
//! ```

use crate::error::{ApiError, ApiResult};
use crate::extension::BoxFuture;
use crate::http::{AppState, limited};
use crate::ratelimit::{Limit, client_ip};
use crate::records::Records;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use mongodb::{Collection, IndexModel};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

pub const LINKS: &str = "_links";
/// Every address may open at most this many public pages a minute, whatever the token.
const ANY_TOKEN: Limit = Limit::per_minute(60, u32::MAX);

type ViewFn = Arc<dyn Fn(PageCtx) -> BoxFuture<'static, ApiResult<Value>> + Send + Sync>;
type SubmitFn = Arc<dyn Fn(PageCtx, Value) -> BoxFuture<'static, ApiResult<Value>> + Send + Sync>;

/// A kind of public page (`Extension::public_pages`).
#[derive(Clone)]
pub struct PublicPage {
    pub(crate) kind: String,
    view: ViewFn,
    submit: Option<SubmitFn>,
    limit: Limit,
}

impl std::fmt::Debug for PublicPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PublicPage")
            .field("kind", &self.kind)
            .field("submits", &self.submit.is_some())
            .finish_non_exhaustive()
    }
}

impl PublicPage {
    /// A page whose content `view` answers (the web app renders it).
    pub fn new<F, Fut>(kind: &str, view: F) -> Self
    where
        F: Fn(PageCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ApiResult<Value>> + Send + 'static,
    {
        Self {
            kind: kind.to_owned(),
            view: Arc::new(move |ctx| -> BoxFuture<'static, _> { Box::pin(view(ctx)) }),
            submit: None,
            limit: Limit::per_minute(30, 600),
        }
    }

    /// What a submission does (its answer goes back to the page). Without it, POST answers 405.
    pub fn on_submit<F, Fut>(mut self, submit: F) -> Self
    where
        F: Fn(PageCtx, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ApiResult<Value>> + Send + 'static,
    {
        self.submit = Some(Arc::new(move |ctx, body| -> BoxFuture<'static, _> {
            Box::pin(submit(ctx, body))
        }));
        self
    }

    /// Requests per minute per address and per organization (default 30 and 600).
    pub fn limit(mut self, limit: Limit) -> Self {
        self.limit = limit;
        self
    }
}

pub(crate) fn check(pages: &[PublicPage]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for p in pages {
        if !crate::extension::valid_name(&p.kind) {
            return Err(format!(
                "public page \"{}\": use lowercase words joined by - or . (2 to 64 characters)",
                p.kind
            ));
        }
        if !seen.insert(p.kind.as_str()) {
            return Err(format!("public page \"{}\" is declared twice", p.kind));
        }
    }
    Ok(())
}

/// What a page's `view` and `on_submit` get.
#[derive(Clone)]
pub struct PageCtx {
    pub records: Records,
    pub org: String,
    pub link: PublicLink,
    /// The link's own data (given when it was made).
    pub data: Value,
}

/// A link to make.
#[derive(Debug, Clone)]
pub struct NewLink {
    kind: String,
    subject: String,
    by: String,
    data: Value,
    max_uses: Option<u32>,
    expires_in: Option<Duration>,
}

impl NewLink {
    /// A link to a page of `kind` about `subject` (a record id), made by `by`.
    pub fn new(kind: &str, subject: &str, by: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            subject: subject.to_owned(),
            by: by.to_owned(),
            data: Value::Null,
            max_uses: None,
            expires_in: None,
        }
    }

    /// Data the page gets back (`ctx.data`).
    pub fn data(mut self, v: Value) -> Self {
        self.data = v;
        self
    }

    /// At most `n` submissions.
    pub fn max_uses(mut self, n: u32) -> Self {
        self.max_uses = Some(n.max(1));
        self
    }

    /// The link stops working after `d`.
    pub fn expires_in(mut self, d: Duration) -> Self {
        self.expires_in = Some(d);
        self
    }
}

/// A link as the API shows it (README `PublicLink`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicLink {
    pub id: String,
    pub kind: String,
    pub subject: String,
    /// `active`, `used`, `expired` or `revoked`.
    pub status: String,
    pub uses: u64,
    pub max_uses: Option<u64>,
    pub created_by: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
    /// Only in the answer that made the link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

fn iso(d: &Document, k: &str) -> Option<String> {
    d.get_datetime(k)
        .ok()
        .and_then(|t| t.try_to_rfc3339_string().ok())
}

#[allow(clippy::cast_sign_loss)]
impl PublicLink {
    pub(crate) fn from_doc(d: &Document) -> Self {
        let uses = d.get_i64("uses").unwrap_or(0).max(0) as u64;
        let max_uses = d.get_i64("maxUses").ok().map(|m| m.max(0) as u64);
        let now = DateTime::now();
        let status = if d.get_datetime("revokedAt").is_ok() {
            "revoked"
        } else if d.get_datetime("expiresAt").is_ok_and(|e| *e <= now) {
            "expired"
        } else if max_uses.is_some_and(|m| uses >= m) {
            "used"
        } else {
            "active"
        };
        Self {
            id: d.get_str("_id").unwrap_or_default().to_owned(),
            kind: d.get_str("kind").unwrap_or_default().to_owned(),
            subject: d.get_str("subject").unwrap_or_default().to_owned(),
            status: status.into(),
            uses,
            max_uses,
            created_by: d.get_str("createdBy").unwrap_or_default().to_owned(),
            created_at: iso(d, "createdAt").unwrap_or_default(),
            expires_at: iso(d, "expiresAt"),
            last_used_at: iso(d, "lastUsedAt"),
            revoked_at: iso(d, "revokedAt"),
            url: None,
        }
    }
}

/// The stored form of a token.
pub fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    db.collection::<Document>(LINKS)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "tokenHash": 1 })
                .options(
                    mongodb::options::IndexOptions::builder()
                        .unique(true)
                        .build(),
                )
                .build(),
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "kind": 1, "subject": 1, "createdAt": -1 })
                .build(),
        ])
        .await?;
    Ok(())
}

/// The public links: `records.links()`.
pub struct Links<'a> {
    records: &'a Records,
}

impl Records {
    /// Public token pages (`Extension::public_pages`).
    pub fn links(&self) -> Links<'_> {
        Links { records: self }
    }
}

impl Links<'_> {
    pub(crate) fn coll(&self) -> Collection<Document> {
        self.records.db.collection(LINKS)
    }

    /// Makes a link; the answer's `url` is the only time the token is shown.
    pub async fn create(&self, org: &str, new: NewLink) -> ApiResult<PublicLink> {
        if self.records.hooks.page(&new.kind).is_none() {
            return Err(ApiError::bad_request(format!(
                "No public page {} in this portal.",
                new.kind
            )));
        }
        self.insert(org, new, "s").await
    }

    /// Keeps a new link, whose page is at `/<at>/<token>`.
    pub(crate) async fn insert(&self, org: &str, new: NewLink, at: &str) -> ApiResult<PublicLink> {
        let token = crate::seal::token(32);
        let now = DateTime::now();
        #[allow(clippy::cast_possible_truncation)]
        let expires = new.expires_in.map(|d| {
            Bson::DateTime(DateTime::from_millis(
                now.timestamp_millis() + d.as_millis() as i64,
            ))
        });
        let row = doc! {
            "_id": uuid::Uuid::new_v4().simple().to_string(), "orgId": org, "kind": &new.kind,
            "subject": &new.subject, "data": new.data.to_string(), "tokenHash": token_hash(&token),
            "maxUses": new.max_uses.map_or(Bson::Null, |m| Bson::Int64(i64::from(m))), "uses": 0_i64,
            "expiresAt": expires.unwrap_or(Bson::Null), "revokedAt": Bson::Null, "lastUsedAt": Bson::Null,
            "createdBy": &new.by, "createdAt": now,
        };
        self.coll().insert_one(&row).await?;
        let mut link = PublicLink::from_doc(&row);
        link.url = Some(format!(
            "{}/{at}/{token}",
            crate::config::portal_url(&self.records.def.id)
        ));
        Ok(link)
    }

    /// The organization's links of a kind and subject (either may be left out), newest first, at most 200.
    pub async fn list(
        &self,
        org: &str,
        kind: Option<&str>,
        subject: Option<&str>,
    ) -> ApiResult<Vec<PublicLink>> {
        let rows = self.rows(org, kind, subject).await?;
        Ok(rows.iter().map(PublicLink::from_doc).collect())
    }

    /// [`Links::list`] as stored.
    pub(crate) async fn rows(
        &self,
        org: &str,
        kind: Option<&str>,
        subject: Option<&str>,
    ) -> ApiResult<Vec<Document>> {
        let mut filter = doc! { "orgId": org };
        if let Some(k) = kind.filter(|k| !k.is_empty()) {
            filter.insert("kind", k);
        }
        if let Some(s) = subject.filter(|s| !s.is_empty()) {
            filter.insert("subject", s);
        }
        Ok(self
            .coll()
            .find(filter)
            .sort(doc! { "createdAt": -1 })
            .limit(200)
            .await?
            .try_collect()
            .await?)
    }

    /// Stops a link working.
    pub async fn revoke(&self, org: &str, id: &str) -> ApiResult<PublicLink> {
        let row = self
            .coll()
            .find_one_and_update(
                doc! { "_id": id, "orgId": org },
                doc! { "$set": { "revokedAt": DateTime::now() } },
            )
            .return_document(ReturnDocument::After)
            .await?
            .ok_or_else(|| ApiError::not_found("This link does not exist."))?;
        Ok(PublicLink::from_doc(&row))
    }

    /// The link of a token (any status).
    pub(crate) async fn find(&self, token: &str) -> ApiResult<Option<Document>> {
        if token.len() < 20 || token.len() > 100 {
            return Ok(None);
        }
        Ok(self
            .coll()
            .find_one(doc! { "tokenHash": token_hash(token) })
            .await?)
    }

    /// Counts one use if the link still works; the link after, or None.
    async fn claim(&self, id: &str) -> ApiResult<Option<Document>> {
        let now = DateTime::now();
        Ok(self
            .coll()
            .find_one_and_update(
                doc! {
                    "_id": id, "revokedAt": Bson::Null,
                    "$and": [
                        { "$or": [{ "expiresAt": Bson::Null }, { "expiresAt": { "$gt": now } }] },
                        { "$or": [{ "maxUses": Bson::Null }, { "$expr": { "$lt": ["$uses", "$maxUses"] } }] },
                    ],
                },
                doc! { "$inc": { "uses": 1_i64 }, "$set": { "lastUsedAt": now } },
            )
            .return_document(ReturnDocument::After)
            .await?)
    }

    /// Somebody opened the page of a link that only shows something.
    pub(crate) async fn opened(&self, id: &str) -> ApiResult<()> {
        let set = doc! { "$inc": { "uses": 1_i64 }, "$set": { "lastUsedAt": DateTime::now() } };
        self.coll().update_one(doc! { "_id": id }, set).await?;
        Ok(())
    }

    async fn unclaim(&self, id: &str) -> ApiResult<()> {
        self.coll()
            .update_one(
                doc! { "_id": id, "uses": { "$gt": 0 } },
                doc! { "$inc": { "uses": -1_i64 } },
            )
            .await?;
        Ok(())
    }
}

// HTTP routes

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/t/{token}", get(open).post(submit))
        .route("/t/{token}/logo", get(logo))
        .route("/o/{org}/links", get(list))
        .route("/o/{org}/links/{id}/revoke", post(revoke))
}

/// The token's link and page kind, rate limited; 404 for an unknown token.
async fn resolve(
    s: &AppState,
    headers: &HeaderMap,
    token: &str,
) -> ApiResult<(Document, PublicPage, Value)> {
    let ip = client_ip(headers);
    s.limiter.check("t", ip.as_deref(), "-", ANY_TOKEN)?;
    let missing = || ApiError::not_found("This link does not exist.");
    let row = s.records.links().find(token).await?.ok_or_else(missing)?;
    let org = row.get_str("orgId").unwrap_or_default().to_owned();
    let page = s
        .records
        .hooks
        .page(row.get_str("kind").unwrap_or_default())
        .cloned()
        .ok_or_else(missing)?;
    s.limiter
        .check(&format!("t:{}", page.kind), ip.as_deref(), &org, page.limit)?;
    let name = s
        .records
        .db
        .collection::<Document>(crate::tenancy::ORGS)
        .find_one(doc! { "_id": &org })
        .await?
        .and_then(|o| o.get_str("name").ok().map(str::to_owned))
        .ok_or_else(missing)?;
    let has_logo = crate::tenancy::logo(&s.records.db, &org).await?.is_some();
    let org_view =
        json!({ "name": name, "logo": has_logo.then(|| format!("/api/t/{token}/logo")) });
    Ok((row, page, org_view))
}

/// 410 `{ error, status, org }` for a link that no longer works.
pub(crate) fn gone(status: &str, org: &Value) -> Response {
    let message = match status {
        "used" => "This link has already been used.",
        "expired" => "This link has expired.",
        _ => "This link is no longer active.",
    };
    (
        StatusCode::GONE,
        Json(json!({ "error": message, "status": status, "org": org })),
    )
        .into_response()
}

fn ctx(s: &AppState, row: &Document) -> PageCtx {
    PageCtx {
        records: s.records.clone(),
        org: row.get_str("orgId").unwrap_or_default().to_owned(),
        link: PublicLink::from_doc(row),
        data: data_of(row),
    }
}

/// The link's own data, given when it was made.
pub(crate) fn data_of(row: &Document) -> Value {
    row.get_str("data")
        .ok()
        .and_then(|d| serde_json::from_str(d).ok())
        .unwrap_or(Value::Null)
}

async fn open(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let (row, page, org) = resolve(&s, &headers, &token).await?;
    let link = PublicLink::from_doc(&row);
    if link.status != "active" {
        return Ok(gone(&link.status, &org));
    }
    let view = (page.view)(ctx(&s, &row)).await?;
    Ok(Json(json!({ "kind": page.kind, "org": org, "page": view })).into_response())
}

async fn submit(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let (row, page, org) = resolve(&s, &headers, &token).await?;
    let Some(on_submit) = page.submit.clone() else {
        return Err(ApiError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "This page takes no answers.",
        ));
    };
    let id = row.get_str("_id").unwrap_or_default().to_owned();
    let Some(claimed) = s.records.links().claim(&id).await? else {
        let now = s
            .records
            .links()
            .coll()
            .find_one(doc! { "_id": &id })
            .await?;
        let status = now
            .as_ref()
            .map_or("revoked".to_owned(), |d| PublicLink::from_doc(d).status);
        return Ok(gone(&status, &org));
    };
    match on_submit(ctx(&s, &claimed), body).await {
        Ok(answer) => Ok(Json(answer).into_response()),
        Err(e) => {
            // The answer was not taken: the use does not count.
            s.records.links().unclaim(&id).await?;
            Err(e)
        }
    }
}

async fn logo(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let (row, _, _) = resolve(&s, &headers, &token).await?;
    let (mime, bytes) =
        crate::tenancy::logo(&s.records.db, row.get_str("orgId").unwrap_or_default())
            .await?
            .ok_or_else(|| ApiError::not_found("No logo."))?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "public, max-age=3600".to_owned()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_owned(),
            ),
        ],
        bytes,
    )
        .into_response())
}

async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    s.org(&headers, &org).await?;
    let items = s
        .records
        .links()
        .list(
            &org,
            q.get("kind").map(String::as_str),
            q.get("subject").map(String::as_str),
        )
        .await?;
    Ok(Json(json!({ "items": items })))
}

async fn revoke(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<PublicLink>> {
    let (user, access) = s.org(&headers, &org).await?;
    let link = s
        .records
        .links()
        .coll()
        .find_one(doc! { "_id": &id, "orgId": &org })
        .await?
        .ok_or_else(|| ApiError::not_found("This link does not exist."))?;
    if limited(&user, &access) && link.get_str("createdBy").ok() != Some(user.email.as_str()) {
        return Err(ApiError::forbidden(
            "Only the person who made this link or an admin can revoke it.",
        ));
    }
    Ok(Json(s.records.links().revoke(&org, &id).await?))
}

/// The address `create` makes: whoever has it is let in, so a text that is kept shows `/s/…` (`/shared/…`) instead.
static PERSONAL: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"/(s|shared)/[A-Za-z0-9_-]{32,}").expect("valid pattern"));

/// Takes the tokens of personal links out of every text in `value`; true when something changed. For what is kept and
/// read by others: the audit log, the text of a message that was sent.
pub fn hide_links(value: &mut Value) -> bool {
    match value {
        Value::String(s) => {
            let hidden = PERSONAL.replace_all(s, "/$1/…").into_owned();
            let changed = hidden != *s;
            *s = hidden;
            changed
        }
        // Every one of them, so nothing that stops at the first change.
        Value::Array(items) => items.iter_mut().map(hide_links).filter(|c| *c).count() > 0,
        Value::Object(map) => map.values_mut().map(hide_links).filter(|c| *c).count() > 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_text_shows_no_personal_link() {
        let token = crate::seal::token(32);
        let mut data = json!({
            "subject": "Hi", "count": 2,
            "values": { "body": format!("Sign: https://legal.dashapp.cloud/s/{token}, or https://x.y/s/{token}.") },
            "list": [format!("<a href=\"https://x.y/s/{token}\">Open</a>"), "https://x.y/s/about-us"],
            "board": format!("https://x.y/shared/{token}"),
        });
        assert!(hide_links(&mut data));
        assert_eq!(
            data,
            json!({
                "subject": "Hi", "count": 2,
                "values": { "body": "Sign: https://legal.dashapp.cloud/s/…, or https://x.y/s/…." },
                "list": ["<a href=\"https://x.y/s/…\">Open</a>", "https://x.y/s/about-us"],
                "board": "https://x.y/shared/…",
            })
        );
        assert!(!hide_links(&mut data));
    }

    #[test]
    fn statuses() {
        let base =
            doc! { "_id": "l1", "kind": "survey", "subject": "s", "uses": 0_i64, "maxUses": 1_i64 };
        assert_eq!(PublicLink::from_doc(&base).status, "active");
        let mut used = base.clone();
        used.insert("uses", 1_i64);
        assert_eq!(PublicLink::from_doc(&used).status, "used");
        let mut expired = base.clone();
        expired.insert("expiresAt", DateTime::from_millis(1));
        assert_eq!(PublicLink::from_doc(&expired).status, "expired");
        let mut revoked = used;
        revoked.insert("revokedAt", DateTime::now());
        assert_eq!(PublicLink::from_doc(&revoked).status, "revoked");
        assert_eq!(token_hash("abc").len(), 64);
        assert!(check(&[PublicPage::new("survey", |_| async { Ok(Value::Null) })]).is_ok());
    }
}
