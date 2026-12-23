//! The media library's routes, and the same work for AI clients. Everybody of the organization who may open the portal
//! works with it.

use super::{Ask, bin, detail, drop_folder, import, library, make, put_files, shift};
use crate::common::{shown, viewer};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::Value;

type Res = ApiResult<Json<Value>>;

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FolderPath {
    /// Like `Brand/Logos`.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct MoveInput {
    /// The folder's path now.
    from: String,
    /// Its whole new path: `Brand/Old logos` renames `Brand/Logos`.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FilesInput {
    /// 1 to 100 `media` records.
    ids: Vec<String>,
    /// Where they go; empty for the top.
    #[serde(default)]
    folder: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/media/library", get(library_route))
        .route("/o/{org}/media/folders", post(make_route))
        .route("/o/{org}/media/folders/move", post(shift_route))
        .route("/o/{org}/media/folders/remove", post(drop_route))
        .route("/o/{org}/media/move", post(move_route))
        .route("/o/{org}/media/remove", post(bin_route))
        .route("/o/{org}/media/import", post(import_route))
        .route("/o/{org}/media/{id}/detail", get(detail_route))
        .merge(super::drive::router())
}

async fn library_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Ask>,
) -> Res {
    shown(&st, &h, &org, async |r| library(r, &org, &q).await).await
}

async fn detail_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    shown(&st, &h, &org, async |r| detail(r, &org, &id).await).await
}

async fn make_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<FolderPath>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(make(&st.records, &org, &i.path, &who.email).await?))
}

async fn shift_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<MoveInput>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let done = shift(&st.records, &org, &i.from, &i.path, &who.email);
    Ok(Json(done.await?))
}

async fn drop_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<FolderPath>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let done = drop_folder(&st.records, &org, &i.path, &who.email);
    Ok(Json(done.await?))
}

async fn move_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<FilesInput>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let done = put_files(&st.records, &org, &i.ids, &i.folder, &who.email);
    Ok(Json(done.await?))
}

async fn bin_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<FilesInput>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(bin(&st.records, &org, &i.ids, &who.email).await?))
}

async fn import_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<import::Wanted>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let done = import::import(&st.records, &org, &i, &who.email);
    Ok(Json(done.await?))
}

// ---- MCP tools ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FileId {
    /// A `media` record.
    id: String,
}

pub fn tools() -> Vec<McpTool> {
    let mut all = vec![
        McpTool::read(
            "browse_media_library",
            "The media library's folders, and the files of one folder or of all of them, 48 a page, with how often each is used.",
            |c: ToolCall, a: Ask| async move { library(&c.state.records, &c.org, &a).await },
        ),
        McpTool::read(
            "get_media_file",
            "One file of the library with its size in pixels and the banners, posts, campaigns and links that use it.",
            |c: ToolCall, a: FileId| async move { detail(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::write(
            "make_media_folder",
            "Makes a folder in the media library.",
            |c: ToolCall, a: FolderPath| async move {
                make(&c.state.records, &c.org, &a.path, &c.actor.email).await
            },
        ),
        McpTool::write(
            "move_media_folder",
            "Renames a folder of the media library or puts it into another one, with everything in it.",
            |c: ToolCall, a: MoveInput| async move {
                shift(&c.state.records, &c.org, &a.from, &a.path, &c.actor.email).await
            },
        ),
        McpTool::write(
            "remove_media_folder",
            "Takes a folder away. What is in it goes one level up; no file is deleted.",
            |c: ToolCall, a: FolderPath| async move {
                drop_folder(&c.state.records, &c.org, &a.path, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "move_media_files",
            "Puts files of the media library into another folder.",
            |c: ToolCall, a: FilesInput| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                put_files(records, &c.org, &a.ids, &a.folder, by).await
            },
        ),
        McpTool::write(
            "import_media",
            "Brings a picture or PDF from a public https address into the media library, at most 10 MB. A video is kept by its address.",
            |c: ToolCall, a: import::Wanted| async move {
                import::import(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
    ];
    all.extend(super::drive::tools());
    all
}
