//! The portal's own API, under `/api/o/{org}/library` for signed-in people and `/api/u` (upload links) and `/api/f`
//! (public files) for everyone else.

use crate::content::{self, Open};
use crate::drive;
use crate::folders::{self, Tree};
use crate::import::Importer;
use crate::library::{self, Bulk, Change, Query as Find};
use crate::model::Viewer;
use crate::organizer::{self, Start};
use crate::posting;
use crate::rules::{self, PresetInput};
use crate::share::{self, LinkInput, OutsideStart};
use crate::upload::{self, NewUpload};
use crate::{dashboard, index};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::internal;
use portal_engine::ratelimit::{Limit, client_ip};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

/// What one address, and one organization, may send through upload links in a minute: parts of 240 KB add up fast.
const OUTSIDE: Limit = Limit::per_minute(1200, 12_000);
const OUTSIDE_START: Limit = Limit::per_minute(60, 1200);
const PUBLIC_FILES: Limit = Limit::per_minute(600, 60_000);

pub fn router(importer: Importer) -> Router<AppState> {
    let import = move |s: State<AppState>, h: HeaderMap, p: Path<String>, b: Json<ImportBody>| {
        import(importer, s, h, p, b)
    };
    Router::new()
        .route("/o/{org}/library/files", get(list))
        .route("/o/{org}/library/files/{id}", get(read).put(change))
        .route("/o/{org}/library/files/{id}/content", get(open))
        .route("/o/{org}/library/files/{id}/delete", post(remove))
        .route("/o/{org}/library/files/{id}/restore", post(restore))
        .route("/o/{org}/library/files/{id}/purge", post(purge))
        .route(
            "/o/{org}/library/files/{id}/versions/{n}/restore",
            post(restore_version),
        )
        .route("/o/{org}/library/bulk", post(bulk))
        .route("/o/{org}/library/folders", get(tree).post(new_folder))
        .route(
            "/o/{org}/library/folders/{id}",
            put(change_folder).delete(remove_folder),
        )
        .route("/o/{org}/library/uploads", post(start))
        .route(
            "/o/{org}/library/uploads/{id}",
            get(progress).delete(cancel),
        )
        .route("/o/{org}/library/uploads/{id}/parts/{n}", put(part))
        .route("/o/{org}/library/uploads/{id}/finish", post(finish))
        .route("/o/{org}/library/import", post(import))
        .route("/o/{org}/library/links", get(links).post(new_link))
        .route("/o/{org}/library/links/{id}/revoke", post(revoke_link))
        .route("/o/{org}/library/storage", get(storage))
        .route("/o/{org}/library/rules", get(all_rules))
        .route("/o/{org}/library/rules/{surface}", put(save_rules))
        .route("/o/{org}/library/presets", post(new_preset))
        .route(
            "/o/{org}/library/presets/{id}",
            put(change_preset).delete(remove_preset),
        )
        .route("/o/{org}/library/sync", post(sync))
        .route(
            "/o/{org}/library/organizer",
            get(organizer_runs).post(organizer_start),
        )
        .route("/o/{org}/library/organizer/{id}", get(organizer_run))
        .route(
            "/o/{org}/library/organizer/{id}/apply",
            post(organizer_apply),
        )
        .route(
            "/o/{org}/library/organizer/{id}/rollback",
            post(organizer_rollback),
        )
        .route("/u/start", post(outside_start))
        .route("/u/{id}", get(outside_progress).delete(outside_cancel))
        .route("/u/{id}/parts/{n}", put(outside_part))
        .route("/u/{id}/finish", post(outside_finish))
        .route("/f/{key}", get(public_file))
        .route("/drive-copies/{pass}", get(drive_copy))
        .route("/posted-files/{pass}/{name}", get(posted_file))
        .route("/internal/posting-address/{org}", post(posting_address))
}

async fn viewer(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    let (user, access) = s.org(headers, org).await?;
    Ok(Viewer {
        admin: !limited(&user, &access),
        email: user.email,
    })
}

/// The signed-in person, or one of the platform's own services working for a person (`portal_engine::internal`): the
/// reel renderer keeps the videos it makes here and reads a reel's media. A service gets exactly what its person has.
async fn uploader(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    let (user, access) = internal::or_signed_in(s, headers, org).await?;
    Ok(Viewer {
        admin: !limited(&user, &access),
        email: user.email,
    })
}

async fn admin(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    let who = viewer(s, headers, org).await?;
    if who.admin {
        Ok(who)
    } else {
        Err(ApiError::forbidden("Only owners and admins can do this."))
    }
}

/// Tells a key that is missing (None) from one that is null (Some(None)).
fn given<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

// Files

async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Find>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    Ok(Json(library::list(&s.records, &org, &q, &who).await?))
}

async fn read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    Ok(Json(library::detail(&s.records, &org, &id, &who).await?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileBody {
    name: Option<String>,
    #[serde(default, deserialize_with = "given")]
    folder: Option<Option<String>>,
    visibility: Option<String>,
    public_days: Option<i64>,
    #[serde(default)]
    new_address: bool,
    #[serde(default, deserialize_with = "given")]
    note: Option<Option<String>>,
}

async fn change(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<FileBody>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    let c = Change {
        name: b.name,
        folder: b.folder,
        visibility: b.visibility,
        public_days: b.public_days,
        new_address: b.new_address,
        note: b.note,
        reason: None,
    };
    library::change(&s.records, &org, &id, &c, &who).await?;
    Ok(Json(library::detail(&s.records, &org, &id, &who).await?))
}

#[derive(Debug, Deserialize)]
struct OpenQuery {
    /// An older version.
    v: Option<i64>,
    /// `1` downloads the file (and remembers it).
    download: Option<String>,
    /// `1` when a person looks at the file itself: its history says who did.
    open: Option<String>,
}

fn asked(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::RANGE).and_then(|v| v.to_str().ok())
}

async fn open(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<OpenQuery>,
) -> ApiResult<Response> {
    let who = uploader(&s, &headers, &org).await?;
    let how = Open {
        version: q.v,
        range: asked(&headers),
        save: q.download.as_deref() == Some("1"),
        look: q.open.as_deref() == Some("1"),
    };
    content::open(&s.records, &org, &id, &how, &who).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Why {
    reason: String,
}

async fn remove(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Why>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    let f = library::delete(&s.records, &org, &id, &b.reason, &who).await?;
    Ok(Json(f.view()))
}

async fn restore(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    let f = library::restore(&s.records, &org, &id, &who).await?;
    Ok(Json(f.view()))
}

async fn purge(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Why>,
) -> ApiResult<StatusCode> {
    let who = viewer(&s, &headers, &org).await?;
    library::purge(&s.records, &org, &id, &b.reason, &who).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn restore_version(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id, n)): Path<(String, String, i64)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    library::restore_version(&s.records, &org, &id, n, &who).await?;
    Ok(Json(library::detail(&s.records, &org, &id, &who).await?))
}

#[derive(Debug, Deserialize)]
struct BulkBody {
    ids: Vec<String>,
    #[serde(flatten)]
    what: Bulk,
}

async fn bulk(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<BulkBody>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    Ok(Json(
        library::bulk(&s.records, &org, &b.ids, &b.what, &who).await?,
    ))
}

// Media organizer

async fn organizer_runs(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    admin(&s, &headers, &org).await?;
    Ok(Json(organizer::list(&s.records, &org).await?))
}

async fn organizer_start(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Start>,
) -> ApiResult<Json<Value>> {
    let who = admin(&s, &headers, &org).await?;
    Ok(Json(organizer::start(&s.records, &org, &b, &who).await?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RunPage {
    page: Option<i64>,
    page_size: Option<i64>,
    status: Option<String>,
}

async fn organizer_run(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<RunPage>,
) -> ApiResult<Json<Value>> {
    admin(&s, &headers, &org).await?;
    let (page, size) = (q.page.unwrap_or(1), q.page_size.unwrap_or(25));
    Ok(Json(
        organizer::detail(&s.records, &org, &id, page, size, q.status.as_deref()).await?,
    ))
}

async fn organizer_apply(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = admin(&s, &headers, &org).await?;
    Ok(Json(organizer::apply(&s.records, &org, &id, &who).await?))
}

async fn organizer_rollback(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = admin(&s, &headers, &org).await?;
    Ok(Json(
        organizer::rollback(&s.records, &org, &id, &who).await?,
    ))
}

// Folders

async fn tree(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    let tree = Tree::load(&s.records, &org).await?;
    let counts = library::folder_counts(&s.records, &org, &who).await?;
    let items: Vec<Value> = tree
        .all()
        .iter()
        .map(|f| {
            let mut v = f.view();
            v["files"] = json!(counts.get(&f.id).copied().unwrap_or(0));
            v["canChange"] = json!(who.admin || f.by == who.email);
            v
        })
        .collect();
    let top = counts.get("top").copied().unwrap_or(0);
    let portals = library::places(&s.records, &org, &who).await?;
    Ok(Json(
        json!({ "items": items, "top": top, "portals": portals }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderBody {
    name: Option<String>,
    #[serde(default, deserialize_with = "given")]
    parent: Option<Option<String>>,
}

async fn new_folder(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<FolderBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = viewer(&s, &headers, &org).await?;
    let name = b.name.unwrap_or_default();
    let parent = b.parent.flatten();
    let f = folders::create(&s.records, &org, &name, parent.as_deref(), &who.email).await?;
    Ok((StatusCode::CREATED, Json(f.view())))
}

async fn change_folder(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<FolderBody>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    let parent = b.parent.as_ref().map(Option::as_deref);
    let f = folders::change(&s.records, &org, &id, b.name.as_deref(), parent, &who).await?;
    Ok(Json(f.view()))
}

async fn remove_folder(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    let moved = folders::delete(&s.records, &org, &id, &who).await?;
    Ok(Json(json!({ "moved": moved })))
}

// Uploads

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartBody {
    name: String,
    size: i64,
    folder: Option<String>,
    visibility: Option<String>,
    /// The file that gets these bytes instead of a new one.
    replace: Option<String>,
    /// Made with the image tools: the history says "edited".
    #[serde(default)]
    edit: bool,
}

async fn start(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<StartBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = uploader(&s, &headers, &org).await?;
    let new = NewUpload {
        name: b.name,
        size: b.size,
        folder: b.folder,
        visibility: b.visibility,
        replace: b.replace,
        source: if b.edit { "edit" } else { "upload" },
        from: None,
    };
    let session = upload::start(&s.records, &org, new, &who).await?;
    Ok((StatusCode::CREATED, Json(session.view())))
}

async fn part(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id, n)): Path<(String, String, i64)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let who = uploader(&s, &headers, &org).await?;
    let session = upload::mine(&s.records, &org, &id, &who).await?;
    upload::part(&s.records, &session, n, &bytes).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn progress(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = uploader(&s, &headers, &org).await?;
    let session = upload::mine(&s.records, &org, &id, &who).await?;
    Ok(Json(upload::progress(&s.records, &session).await?))
}

async fn finish(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = uploader(&s, &headers, &org).await?;
    let session = upload::mine(&s.records, &org, &id, &who).await?;
    let f = upload::finish(&s.records, &session, &who).await?;
    Ok(Json(upload::answer(&s.records, &f, &who).await?))
}

async fn cancel(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let who = viewer(&s, &headers, &org).await?;
    let session = upload::mine(&s.records, &org, &id, &who).await?;
    upload::cancel(&s.records, &session).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportBody {
    url: String,
    #[serde(default)]
    name: String,
    folder: Option<String>,
    visibility: Option<String>,
}

async fn import(
    importer: Importer,
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ImportBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = viewer(&s, &headers, &org).await?;
    let new = NewUpload {
        name: b.name,
        folder: b.folder,
        visibility: b.visibility,
        ..NewUpload::default()
    };
    let f = importer.import(&s.records, &org, &b.url, new, &who).await?;
    let v = upload::answer(&s.records, &f, &who).await?;
    Ok((StatusCode::CREATED, Json(v)))
}

// Upload links

async fn links(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    Ok(Json(share::list(&s.records, &org, &who).await?))
}

async fn new_link(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<LinkInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = viewer(&s, &headers, &org).await?;
    let v = share::create(&s.records, &org, &b, &who.email).await?;
    Ok((StatusCode::CREATED, Json(v)))
}

async fn revoke_link(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    Ok(Json(share::revoke(&s.records, &org, &id, &who).await?))
}

// Storage, rules, presets, sync

#[derive(Debug, Deserialize)]
struct Days {
    days: Option<i64>,
}

async fn storage(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Days>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&s, &headers, &org).await?;
    let days = q.days.unwrap_or(30);
    Ok(Json(
        dashboard::summary(&s.records, &org, days, &who).await?,
    ))
}

/// Everyone sees the rules: the browser checks and shrinks files with them before sending.
async fn all_rules(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&s, &headers, &org).await?;
    Ok(Json(rules::view(&s.records, &org).await?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesBody {
    values: Map<String, Value>,
    version: Option<i64>,
}

async fn save_rules(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, surface)): Path<(String, String)>,
    Json(b): Json<RulesBody>,
) -> ApiResult<Json<Value>> {
    let who = admin(&s, &headers, &org).await?;
    let r = rules::save(&s.records, &org, &surface, &b.values, b.version, &who.email).await?;
    Ok(Json(r.view()))
}

async fn new_preset(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<PresetInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = admin(&s, &headers, &org).await?;
    let v = rules::save_preset(&s.records, &org, None, &b, &who.email).await?;
    Ok((StatusCode::CREATED, Json(v)))
}

async fn change_preset(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<PresetInput>,
) -> ApiResult<Json<Value>> {
    let who = admin(&s, &headers, &org).await?;
    Ok(Json(
        rules::save_preset(&s.records, &org, Some(&id), &b, &who.email).await?,
    ))
}

async fn remove_preset(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let who = admin(&s, &headers, &org).await?;
    rules::delete_preset(&s.records, &org, &id, &who.email).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncBody {
    portal: Option<String>,
}

/// Asks the other portals to tell about their files again.
async fn sync(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SyncBody>,
) -> ApiResult<StatusCode> {
    let who = admin(&s, &headers, &org).await?;
    index::ask(&s.records, &org, b.portal.as_deref(), &who.email).await?;
    Ok(StatusCode::ACCEPTED)
}

// People outside: no session, only the link's token or the key of one upload

/// The key one upload got when it started.
const KEY: &str = "x-upload-key";

async fn outside_session(
    s: &AppState,
    headers: &HeaderMap,
    id: &str,
) -> ApiResult<upload::Session> {
    let ip = client_ip(headers);
    s.limiter.check("u", ip.as_deref(), "-", OUTSIDE)?;
    let key = headers
        .get(KEY)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    upload::outside(&s.records, id, key).await
}

async fn outside_start(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<OutsideStart>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let ip = client_ip(&headers);
    s.limiter
        .check("u-start", ip.as_deref(), "-", OUTSIDE_START)?;
    Ok((
        StatusCode::CREATED,
        Json(share::start(&s.records, &b).await?),
    ))
}

async fn outside_part(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((id, n)): Path<(String, i64)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let session = outside_session(&s, &headers, &id).await?;
    upload::part(&s.records, &session, n, &bytes).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn outside_progress(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let session = outside_session(&s, &headers, &id).await?;
    Ok(Json(upload::progress(&s.records, &session).await?))
}

async fn outside_finish(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let session = outside_session(&s, &headers, &id).await?;
    let f = upload::finish(&s.records, &session, &share::maker(&session)).await?;
    Ok(Json(json!({ "name": f.name, "size": f.size })))
}

async fn outside_cancel(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let session = outside_session(&s, &headers, &id).await?;
    upload::cancel(&s.records, &session).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The bytes of a file that is being copied to Google Drive, for Integrations.
async fn drive_copy(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(pass): Path<String>,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    s.limiter
        .check("drive-copy", ip.as_deref(), "-", PUBLIC_FILES)?;
    drive::read(&s.records, &pass).await
}

/// A picture or video of a post, for the social network it goes to.
async fn posted_file(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((pass, _name)): Path<(String, String)>,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    s.limiter
        .check("posted-file", ip.as_deref(), "-", PUBLIC_FILES)?;
    posting::read(&s.records, &pass, asked(&headers)).await
}

#[derive(Deserialize)]
struct PostingBody {
    url: String,
}

/// Marketing asks for the address a network may fetch a file at (`portal_engine::internal`: never from outside).
async fn posting_address(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<PostingBody>,
) -> ApiResult<Json<Value>> {
    internal::only(&s, &headers)?;
    let url = posting::address(&s.records, &org, &b.url).await?;
    Ok(Json(json!({ "url": url })))
}

async fn public_file(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    s.limiter.check("f", ip.as_deref(), "-", PUBLIC_FILES)?;
    content::public(&s.records, &key, asked(&headers)).await
}
