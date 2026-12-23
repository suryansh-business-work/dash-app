//! The organization's Google Drive beside the media library. Marketing holds no key: every look and change is asked of
//! Integrations (`marketing.connection-requests.created`, kinds `drive.*`), which answers with what the Drive says.
//!
//! - Everybody who may open the portal browses the Drive, sees who a file is shared with and takes pictures and PDFs
//!   (at most 8 MB) into the library, where they keep the Drive's address as where they came from.
//! - Sharing a file, taking a share back and counting the whole Drive are for owners and admins.
//! - How far the connection reaches (only what it made, the whole Drive read only, or sharing too) is set on the
//!   connection in Integrations; the status says it, with checks that say what to do.

use super::import::{Found, Wanted, keep};
use crate::common::{fields, manager, refuse, viewer};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use portal_engine::asks::{Line, file_of};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use url::Url;

/// How Marketing asks Integrations; the reel studio asks the same way, so the answers are kept in one place.
pub const LINE: Line = Line {
    portal: "marketing",
    table: "marketing_connection_requests",
    fallback: "Integrations could not reach Google Drive.",
};
/// Reading a file of 8 MB, or a thousand files five times over, takes longer than a question.
const SLOW: Duration = Duration::from_secs(90);
/// At most this many files come into the library at once.
pub const AT_ONCE: usize = 20;
const TYPES: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "application/pdf",
];

/// Integrations' answers come back on this event.
pub fn bindings() -> [String; 1] {
    [portal_engine::asks::HEARD.to_owned()]
}

/// Keeps Integrations' answer to a question of this portal. False for every other event.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    if ev.kind != portal_engine::asks::HEARD {
        return Ok(false);
    }
    LINE.heard(records, ev)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    Ok(true)
}

async fn ask(records: &Records, org: &str, kind: &str, args: Value, by: &str) -> ApiResult<Value> {
    Ok(LINE.ask(records, org, kind, "", args, by).await?)
}

async fn ask_long(
    records: &Records,
    org: &str,
    kind: &str,
    args: Value,
    by: &str,
) -> ApiResult<Value> {
    let asked = portal_engine::asks::Asked {
        kind,
        connection: "",
        args,
        by,
    };
    Ok(LINE.ask_within(records, org, asked, SLOW).await?)
}

/// What the connection is and may do, the space the Drive uses, and checks that say what to fix.
pub async fn status(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    let s = match ask(records, org, "drive.status", json!({}), by).await {
        Ok(s) => s,
        Err(e) => {
            let check = json!({ "id": "connection", "ok": false, "text": e.message });
            return Ok(json!({ "connected": false, "error": e.message, "checks": [check] }));
        }
    };
    let num = |k: &str| s["storage"][k].as_i64();
    let full = match (num("usage"), num("limit")) {
        (Some(u), Some(l)) if l > 0 => Some(u * 100 / l),
        _ => None,
    };
    let checks = vec![
        json!({ "id": "connection", "ok": true, "text": format!("Connected as {}.", s["email"].as_str().unwrap_or("the Drive's owner")) }),
        json!({ "id": "browse", "ok": s["canBrowse"] == json!(true),
            "text": if s["canBrowse"] == json!(true) { "The whole Drive can be browsed." }
                else { "Only files made through the connection can be seen: set its access to read or manage in Integrations and authorize again." } }),
        json!({ "id": "share", "ok": s["canShare"] == json!(true),
            "text": if s["canShare"] == json!(true) { "Files of the Drive can be shared from here." }
                else { "Sharing needs the access manage on the connection in Integrations." } }),
        json!({ "id": "space", "ok": full.is_none_or(|f| f < 90),
            "text": full.map_or_else(|| "The Drive has no storage limit.".to_owned(), |f| format!("{f}% of the Drive's space is used.")) }),
    ];
    let mut v = s;
    v["connected"] = json!(true);
    v["percentUsed"] = json!(full);
    v["checks"] = json!(checks);
    Ok(v)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Browse {
    /// Part of a file's name.
    pub search: String,
    /// image, video, audio, pdf, folder, or empty for any.
    pub kind: String,
    /// A folder's id: only what is directly in it.
    pub folder: String,
    /// A shared drive's id, from list_drive_shared_drives; empty for My Drive and everything shared.
    pub drive: String,
    /// From the last page's nextPageToken.
    pub page_token: String,
}

/// One page of files of the Drive, folders first, newest first.
pub async fn files(records: &Records, org: &str, b: &Browse, by: &str) -> ApiResult<Value> {
    let args = json!({ "search": b.search, "kind": b.kind, "folder": b.folder, "drive": b.drive,
        "pageToken": b.page_token, "pageSize": 50 });
    ask(records, org, "drive.files", args, by).await
}

pub async fn drives(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    ask(records, org, "drive.drives", json!({}), by).await
}

pub async fn permissions(records: &Records, org: &str, file: &str, by: &str) -> ApiResult<Value> {
    ask(
        records,
        org,
        "drive.permissions",
        json!({ "file": file }),
        by,
    )
    .await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Share {
    /// user, group, domain or anyone (with the link).
    #[serde(rename = "type")]
    pub to: String,
    /// reader, commenter or writer.
    pub role: String,
    /// For a user or a group.
    pub email: String,
    /// For a domain, like example.com.
    pub domain: String,
    /// Google emails the user or group that the file was shared.
    pub notify: bool,
}

/// The same rules as the form's, so a wrong answer never reaches the Drive.
pub fn check_share(s: &Share) -> ApiResult<()> {
    let mut problems = Vec::new();
    if !["user", "group", "domain", "anyone"].contains(&s.to.as_str()) {
        problems.push(("type", "Pick who to share with"));
    }
    if !["reader", "commenter", "writer"].contains(&s.role.as_str()) {
        problems.push(("role", "Pick reader, commenter or writer"));
    }
    if matches!(s.to.as_str(), "user" | "group") && !portal_engine::values::is_email(s.email.trim())
    {
        problems.push(("email", "Give an email address"));
    }
    if s.to == "domain" && !portal_engine::net::domain_ok(&s.domain.trim().to_lowercase()) {
        problems.push(("domain", "Write the domain like example.com"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(fields(&problems))
    }
}

pub async fn share(
    records: &Records,
    org: &str,
    file: &str,
    s: &Share,
    by: &str,
) -> ApiResult<Value> {
    check_share(s)?;
    let args = json!({ "file": file, "type": s.to, "role": s.role, "email": s.email.trim(),
        "domain": s.domain.trim(), "notify": s.notify });
    ask(records, org, "drive.share", args, by).await
}

pub async fn unshare(
    records: &Records,
    org: &str,
    file: &str,
    permission: &str,
    by: &str,
) -> ApiResult<Value> {
    let args = json!({ "file": file, "permission": permission });
    ask(records, org, "drive.unshare", args, by).await
}

/// How much of the Drive (or of one folder) is pictures, videos and the rest, and which files are there twice.
pub async fn scan(records: &Records, org: &str, folder: &str, by: &str) -> ApiResult<Value> {
    ask_long(records, org, "drive.scan", json!({ "folder": folder }), by).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Take {
    /// 1 to 20 file ids of the Drive.
    pub files: Vec<String>,
    /// The library's folder they go into, like `Brand/Logos`; empty for the top.
    pub folder: String,
    /// logo, background, photo, sticker or document; empty lets each file say.
    pub kind: String,
    pub tags: Vec<String>,
}

/// Takes files of the Drive into the media library, one by one: each says whether it came and why not.
pub async fn take(records: &Records, org: &str, t: &Take, by: &str) -> ApiResult<Value> {
    if t.files.is_empty() || t.files.len() > AT_ONCE {
        return Err(fields(&[("files", "Pick 1 to 20 files")]));
    }
    if let Err(why) = super::tidy(&t.folder) {
        return Err(fields(&[("folder", why)]));
    }
    if !t.kind.is_empty() && !super::import::KINDS.contains(&t.kind.as_str()) {
        return Err(fields(&[("kind", "Pick what it is for")]));
    }
    let mut done = Vec::new();
    for id in &t.files {
        let outcome = take_one(records, org, t, id, by).await;
        done.push(match outcome {
            Ok(file) => {
                let made = &file["file"];
                json!({ "file": id, "ok": true, "media": made["id"], "name": made["values"]["name"] })
            }
            Err(e) => json!({ "file": id, "ok": false, "error": e.message }),
        });
    }
    let took = done.iter().filter(|d| d["ok"] == json!(true)).count();
    Ok(json!({ "took": took, "files": done }))
}

async fn take_one(records: &Records, org: &str, t: &Take, id: &str, by: &str) -> ApiResult<Value> {
    if !id_ok(id) {
        return Err(refuse("That is not a file of the Drive."));
    }
    let answer = ask_long(records, org, "drive.fetch", json!({ "file": id }), by).await?;
    let (name, mime, bytes) = file_of(&answer)?;
    let Some(mime) = TYPES.into_iter().find(|m| *m == mime) else {
        return Err(refuse(format!(
            "{name}: the library takes PNG, JPEG, WebP and GIF pictures and PDFs. Keep videos by a public address."
        )));
    };
    let wanted = Wanted {
        folder: t.folder.clone(),
        kind: t.kind.clone(),
        tags: t.tags.clone(),
        ..Wanted::default()
    };
    let came = format!("https://drive.google.com/file/d/{id}/view");
    let u = Url::parse(&came).map_err(|_| refuse("That is not a file of the Drive."))?;
    keep(
        records,
        org,
        &wanted,
        &u,
        Found::File { name, mime, bytes },
        by,
    )
    .await
}

/// A Drive id: letters, digits, `-` and `_`.
fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;
type At = Path<(String, String)>;

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Scan {
    /// A folder's id; empty counts the whole Drive (the first 5,000 files).
    pub folder: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/drive/status", get(status_route))
        .route("/o/{org}/drive/files", get(files_route))
        .route("/o/{org}/drive/drives", get(drives_route))
        .route(
            "/o/{org}/drive/files/{id}/permissions",
            get(permissions_route).post(share_route),
        )
        .route(
            "/o/{org}/drive/files/{id}/permissions/{permission}",
            delete(unshare_route),
        )
        .route("/o/{org}/drive/import", post(take_route))
        .route("/o/{org}/drive/scan", post(scan_route))
}

async fn status_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(status(&st.records, &org, &who.email).await?))
}

async fn files_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(b): Query<Browse>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(files(&st.records, &org, &b, &who.email).await?))
}

async fn drives_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(drives(&st.records, &org, &who.email).await?))
}

async fn permissions_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(permissions(&st.records, &org, &id, &who.email).await?))
}

async fn share_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(s): Json<Share>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(share(&st.records, &org, &id, &s, &who.email).await?))
}

async fn unshare_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, permission)): Path<(String, String, String)>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        unshare(&st.records, &org, &id, &permission, &who.email).await?,
    ))
}

async fn take_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(t): Json<Take>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(take(&st.records, &org, &t, &who.email).await?))
}

async fn scan_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Scan>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(scan(&st.records, &org, &s.folder, &who.email).await?))
}

// ---- MCP tools ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FileArg {
    /// A file id of the Drive, from browse_drive.
    file: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ShareArgs {
    file: String,
    share: Share,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct UnshareArgs {
    file: String,
    /// The permission's id, from list_drive_file_sharing.
    permission: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "drive_status",
            "The organization's Google Drive: the account, how far the connection reaches, the space used and checks that say what to fix.",
            |c: ToolCall, _: Nothing| async move { status(&c.state.records, &c.org, &c.actor.email).await },
        ),
        McpTool::read(
            "browse_drive",
            "One page of files of the Google Drive (50), folders first: search by name, by kind, in a folder or a shared drive.",
            |c: ToolCall, b: Browse| async move { files(&c.state.records, &c.org, &b, &c.actor.email).await },
        ),
        McpTool::read(
            "list_drive_shared_drives",
            "The shared drives the Google Drive connection can open.",
            |c: ToolCall, _: Nothing| async move { drives(&c.state.records, &c.org, &c.actor.email).await },
        ),
        McpTool::read(
            "list_drive_file_sharing",
            "Who one file of the Google Drive is shared with, and as what.",
            |c: ToolCall, a: FileArg| async move {
                permissions(&c.state.records, &c.org, &a.file, &c.actor.email).await
            },
        ),
        McpTool::write(
            "share_drive_file",
            "Shares a file of the Google Drive with a person, a group, a domain or anyone with the link.",
            |c: ToolCall, a: ShareArgs| async move {
                share(&c.state.records, &c.org, &a.file, &a.share, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "unshare_drive_file",
            "Takes one share of a file of the Google Drive back.",
            |c: ToolCall, a: UnshareArgs| async move {
                unshare(&c.state.records, &c.org, &a.file, &a.permission, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "import_from_drive",
            "Takes 1 to 20 pictures or PDFs (at most 8 MB each) of the Google Drive into the media library; says for each whether it came.",
            |c: ToolCall, t: Take| async move { take(&c.state.records, &c.org, &t, &c.actor.email).await },
        ),
        McpTool::read(
            "count_drive",
            "How much of the Google Drive (or one folder) is pictures, videos, documents and the rest, and the files it holds twice.",
            |c: ToolCall, s: Scan| async move { scan(&c.state.records, &c.org, &s.folder, &c.actor.email).await },
        ),
    ]
}
