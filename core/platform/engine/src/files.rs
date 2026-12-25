//! Files for `file` fields (README "Files"): stored with GridFS in the portal's own database (bucket `_files`), each
//! one tied to the organization it was uploaded in. The type is read from the file's first bytes, never taken from
//! the browser. A record stores `{ id, name, mime, size }`; the engine fills those in from the stored file.
//!
//! Files no record points at (not even a deleted one, so restoring keeps them) are removed by [`sweep`] once they
//! are a day old.

use crate::error::{ApiError, ApiResult};
use crate::file_events::Place;
use crate::http::AppState;
use crate::values::{FieldErrors, is_id};
use axum::body::{Body, Bytes};
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures::{AsyncReadExt, AsyncWriteExt, TryStreamExt};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::gridfs::GridFsBucket;
use mongodb::options::GridFsBucketOptions;
use mongodb::{Database, IndexModel};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub const BUCKET: &str = "_files";
pub const DEFAULT_SIZE_MB: u32 = 10;
pub const MAX_SIZE_MB: u32 = 25;
/// At most this many files in a `multiple` field.
pub const MAX_FILES: usize = 10;
/// Files older than this that no record uses are removed.
pub const ORPHAN_AFTER_MS: i64 = 24 * 3_600_000;
const NAME_MAX: usize = 200;

const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const PPTX: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

/// Every type the portals take: images, PDF, office documents, CSV and plain text. It is also the default `accept`.
pub const KNOWN_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "application/pdf",
    DOCX,
    XLSX,
    PPTX,
    "application/msword",
    "application/vnd.ms-excel",
    "application/vnd.ms-powerpoint",
    "text/csv",
    "text/plain",
];

/// Videos, such as a screen recording. Only a field whose `accept` names them takes one.
pub const VIDEO_TYPES: &[&str] = &["video/mp4", "video/webm", "video/quicktime"];

/// `image/*` matches every image type; anything else matches only itself.
pub fn mime_matches(accept: &str, mime: &str) -> bool {
    match accept.strip_suffix("/*") {
        Some(kind) => mime
            .strip_prefix(kind)
            .is_some_and(|rest| rest.starts_with('/')),
        None => accept == mime,
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The video type of an MP4 or QuickTime container (`ftyp`) or of WebM (EBML).
fn sniff_video(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return contains(&b[..b.len().min(64)], b"webm").then_some("video/webm");
    }
    if b.get(4..8)? != b"ftyp" {
        return None;
    }
    // The same container also holds sounds and pictures.
    match b.get(8..12)? {
        b"qt  " => Some("video/quicktime"),
        b"isom" | b"iso2" | b"iso4" | b"iso5" | b"iso6" | b"mp41" | b"mp42" | b"avc1" | b"M4V "
        | b"dash" | b"MSNV" | b"3gp4" | b"3gp5" => Some("video/mp4"),
        _ => None,
    }
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The file's type from its first bytes ("magic numbers"). Office documents are told apart by what their ZIP or
/// OLE container holds (or, for the old binary formats, by the name's extension); CSV and plain text, which have
/// no signature, by the extension and valid UTF-8 without NUL bytes. `None` for anything else.
pub fn sniff(bytes: &[u8], name: &str) -> Option<&'static str> {
    let b = bytes;
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if b.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if let Some(video) = sniff_video(b) {
        return Some(video);
    }
    if b.starts_with(b"PK\x03\x04") {
        if !contains(b, b"[Content_Types].xml") {
            return None;
        }
        return if contains(b, b"word/") {
            Some(DOCX)
        } else if contains(b, b"ppt/") {
            Some(PPTX)
        } else if contains(b, b"xl/") {
            Some(XLSX)
        } else {
            None
        };
    }
    let ext = extension(name);
    if b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return match ext.as_str() {
            "doc" => Some("application/msword"),
            "xls" => Some("application/vnd.ms-excel"),
            "ppt" => Some("application/vnd.ms-powerpoint"),
            _ => None,
        };
    }
    let text = !b.is_empty() && !b.contains(&0) && std::str::from_utf8(b).is_ok();
    match ext.as_str() {
        "csv" if text => Some("text/csv"),
        "txt" if text => Some("text/plain"),
        _ => None,
    }
}

/// A file name safe to store and show: no folders, no control characters, at most 200 characters.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX)
        .collect();
    let clean = clean.trim();
    if clean.is_empty() || clean == "." || clean == ".." {
        "file".into()
    } else {
        clean.to_owned()
    }
}

/// Images and PDFs open in the browser; everything else downloads.
pub fn inline(mime: &str) -> bool {
    mime.starts_with("image/") || mime == "application/pdf"
}

/// `Content-Disposition` with an ASCII fallback name and the full UTF-8 name (RFC 6266).
pub fn content_disposition(mime: &str, name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| {
            if (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    let kind = if inline(mime) { "inline" } else { "attachment" };
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// A stored file, as records keep it.
#[derive(Debug, Clone, PartialEq)]
pub struct FileMeta {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

impl FileMeta {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "mime": self.mime, "size": self.size })
    }

    pub(crate) fn from_doc(d: &Document) -> Option<Self> {
        let meta = d.get_document("metadata").ok()?;
        #[allow(clippy::cast_sign_loss)]
        let size = match d.get("length") {
            Some(Bson::Int64(n)) => *n as u64,
            Some(Bson::Int32(n)) => *n as u64,
            _ => 0,
        };
        Some(Self {
            id: d.get_str("_id").ok()?.to_owned(),
            name: d.get_str("filename").unwrap_or("file").to_owned(),
            mime: meta.get_str("mime").ok()?.to_owned(),
            size,
        })
    }
}

pub fn bucket(db: &Database) -> GridFsBucket {
    db.gridfs_bucket(
        GridFsBucketOptions::builder()
            .bucket_name(BUCKET.to_owned())
            .build(),
    )
}

pub(crate) fn files_coll(db: &Database) -> mongodb::Collection<Document> {
    db.collection(&format!("{BUCKET}.files"))
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    files_coll(db)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "metadata.orgId": 1, "_id": 1 })
                .build(),
            IndexModel::builder().keys(doc! { "uploadDate": 1 }).build(),
        ])
        .await?;
    db.collection::<Document>(HELD)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "files": 1 })
                .build(),
        )
        .await?;
    Ok(())
}

/// Files that something other than a record needs, one document per `org|key`.
const HELD: &str = "_files_held";

/// Keeps uploaded files that no record has (yet), such as the photos of a request that waits for an answer: from now on
/// `key` needs `ids` and nothing else, or nothing at all when there are none. [`sweep`] leaves them alone.
pub async fn hold(
    db: &Database,
    org: &str,
    key: &str,
    ids: &[String],
) -> Result<(), mongodb::error::Error> {
    let held = db.collection::<Document>(HELD);
    let one = doc! { "_id": format!("{org}|{key}") };
    if ids.is_empty() {
        held.delete_one(one).await?;
    } else {
        held.update_one(one, doc! { "$set": { "orgId": org, "files": ids } })
            .upsert(true)
            .await?;
    }
    Ok(())
}

/// The organization's stored files among `ids`, by id. One that is held back ([`crate::file_checks`]) is not among them:
/// nobody sees it anywhere, and no record takes it up.
pub async fn lookup(
    db: &Database,
    org: &str,
    ids: &[String],
) -> Result<HashMap<String, FileMeta>, mongodb::error::Error> {
    find(db, org, ids, doc! { "metadata.held": { "$ne": true } }).await
}

/// The same with the files that are held back.
pub(crate) async fn any(
    db: &Database,
    org: &str,
    ids: &[String],
) -> Result<HashMap<String, FileMeta>, mongodb::error::Error> {
    find(db, org, ids, Document::new()).await
}

async fn find(
    db: &Database,
    org: &str,
    ids: &[String],
    mut filter: Document,
) -> Result<HashMap<String, FileMeta>, mongodb::error::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    filter.extend(doc! { "_id": { "$in": ids }, "metadata.orgId": org });
    let docs: Vec<Document> = files_coll(db).find(filter).await?.try_collect().await?;
    Ok(docs
        .iter()
        .filter_map(FileMeta::from_doc)
        .map(|f| (f.id.clone(), f))
        .collect())
}

/// An image's width and height from its header; `None` for anything else.
pub fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let b = bytes;
    let be16 = |i: usize| Some(u32::from(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?])));
    let le16 = |i: usize| Some(u32::from(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?])));
    let le24 = |i: usize| Some(le16(i)? | (u32::from(*b.get(i + 2)?) << 16));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((
            u32::from_be_bytes(b.get(16..20)?.try_into().ok()?),
            u32::from_be_bytes(b.get(20..24)?.try_into().ok()?),
        ));
    }
    if b.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP" {
        return match b.get(12..16)? {
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            b"VP8 " => Some((le16(26)? & 0x3FFF, le16(28)? & 0x3FFF)),
            b"VP8L" => {
                let bits = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
                Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
            }
            _ => None,
        };
    }
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    // JPEG: segment by segment to the frame header (SOF), which holds height then width.
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xFF {
            return None;
        }
        match *b.get(i + 1)? {
            0xFF => i += 1,
            0x01 | 0xD0..=0xD8 => i += 2,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Some((be16(i + 7)?, be16(i + 5)?));
            }
            _ => i += 2 + usize::try_from(be16(i + 2)?).ok()?,
        }
    }
}

/// [`store`], and tells the other portals about the file (`file_events`).
pub async fn save(
    records: &crate::records::Records,
    org: &str,
    by: &str,
    name: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<FileMeta, mongodb::error::Error> {
    save_for(records, org, by, name, mime, bytes, &Place::default()).await
}

async fn save_for(
    records: &crate::records::Records,
    org: &str,
    by: &str,
    name: &str,
    mime: &str,
    bytes: &[u8],
    place: &Place,
) -> Result<FileMeta, mongodb::error::Error> {
    let meta = store(&records.db, org, by, name, mime, bytes).await?;
    // The file is there; a failed word about it is said again by `file_events::announce`.
    if let Err(e) = crate::file_events::created(records, org, &meta.id, place).await {
        tracing::warn!(error = %e, file = %meta.id, "telling about a stored file failed");
    }
    Ok(meta)
}

/// Stores `bytes` for `org` and returns what records keep of it. Other portals hear of it within the hour;
/// [`save`] tells them at once.
pub async fn store(
    db: &Database,
    org: &str,
    by: &str,
    name: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<FileMeta, mongodb::error::Error> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut metadata = doc! { "orgId": org, "mime": mime, "uploadedBy": by };
    if let Some((width, height)) = dimensions(bytes) {
        metadata.insert("width", i64::from(width));
        metadata.insert("height", i64::from(height));
    }
    write_stream(&bucket(db), name, &id, metadata, bytes).await?;
    Ok(FileMeta {
        id,
        name: name.to_owned(),
        mime: mime.to_owned(),
        size: bytes.len() as u64,
    })
}

/// Writes `bytes` into `bucket` as `name` under `id`; a write that fails leaves nothing behind.
pub(crate) async fn write_stream(
    bucket: &GridFsBucket,
    name: &str,
    id: &str,
    metadata: Document,
    bytes: &[u8],
) -> Result<(), mongodb::error::Error> {
    let mut up = bucket
        .open_upload_stream(name)
        .id(Bson::String(id.to_owned()))
        .metadata(metadata)
        .await?;
    let written = async {
        up.write_all(bytes).await?;
        up.close().await
    }
    .await;
    if let Err(e) = written {
        let _ = up.abort().await;
        return Err(mongodb::error::Error::custom(e.to_string()));
    }
    Ok(())
}

/// Removes the files uploaded before `cutoff` that no record (deleted ones included) of any `file` field uses
/// and nothing holds ([`hold`]).
/// Returns how many it removed. A file is only ever removed after this check, so a record never loses one it holds.
pub async fn sweep(
    records: &crate::records::Records,
    cutoff: DateTime,
) -> Result<u64, mongodb::error::Error> {
    let db = &records.db;
    let old: Vec<Document> = files_coll(db)
        .find(doc! { "uploadDate": { "$lt": cutoff } })
        .projection(doc! { "_id": 1, "metadata.orgId": 1, "filename": 1 })
        .await?
        .try_collect()
        .await?;
    let mut by_org: HashMap<String, Vec<String>> = HashMap::new();
    let names: HashMap<&str, &str> = old
        .iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?, d.get_str("filename").ok()?)))
        .collect();
    for d in &old {
        if let (Ok(id), Ok(meta)) = (d.get_str("_id"), d.get_document("metadata")) {
            by_org
                .entry(meta.get_str("orgId").unwrap_or_default().to_owned())
                .or_default()
                .push(id.to_owned());
        }
    }
    let fields: Vec<(&str, String)> = records
        .def
        .modules
        .iter()
        .flat_map(|m| {
            m.fields
                .iter()
                .filter(|f| f.kind == crate::def::FieldType::File)
                .map(|f| (m.id.as_str(), format!("values.{}.id", f.key)))
        })
        .collect();
    let bucket = bucket(db);
    let mut removed = 0;
    for (org, ids) in by_org {
        for batch in ids.chunks(500) {
            // Images of records (`media.rs`) count as used too.
            let mut used: HashSet<String> = crate::media::used(db, &org, batch)
                .await?
                .into_iter()
                .collect();
            let held = db
                .collection::<Document>(HELD)
                .distinct("files", doc! { "orgId": &org, "files": { "$in": batch } })
                .await?;
            used.extend(held.iter().filter_map(|b| b.as_str().map(str::to_owned)));
            for (module, path) in &fields {
                let found = records
                    .coll(module)
                    .distinct(
                        path.as_str(),
                        doc! { "orgId": &org, path.as_str(): { "$in": batch } },
                    )
                    .await?;
                used.extend(found.iter().filter_map(|b| b.as_str().map(str::to_owned)));
            }
            for id in batch.iter().filter(|id| !used.contains(*id)) {
                match bucket.delete(Bson::String(id.clone())).await {
                    Ok(()) => {
                        removed += 1;
                        let name = names.get(id.as_str()).copied().unwrap_or("file");
                        crate::file_events::deleted(records, &org, id, name).await?;
                    }
                    Err(e) if matches!(*e.kind, mongodb::error::ErrorKind::GridFs(_)) => {} // already gone
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(removed)
}

/// Field problems with an uploaded file, keyed `file` like a form field.
fn file_error(message: impl Into<String>) -> ApiError {
    let mut fields = FieldErrors::new();
    fields.insert("file".into(), message.into());
    ApiError::invalid(fields)
}

/// `POST /api/o/:org/files[?module=&field=]` (multipart, part `file`): stores one file and answers
/// `{ id, name, mime, size }`. With `module` and `field`, the file must also fit that field's `accept` and size.
pub async fn upload(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    mut multipart: Multipart,
) -> ApiResult<Response> {
    let (user, _) = s.org(&headers, &org).await?;
    let def = s.records.def_for(&org);
    let field = match (q.get("module"), q.get("field")) {
        (Some(m), Some(f)) => Some(
            crate::records::module_of(&def, m)?
                .field(f)
                .filter(|f| f.kind == crate::def::FieldType::File)
                .ok_or_else(|| ApiError::bad_request(format!("{f} is not a file field.")))?,
        ),
        (None, None) => None,
        _ => {
            return Err(ApiError::bad_request(
                "Send both module and field, or neither.",
            ));
        }
    };
    let max = field.map_or(u64::from(MAX_SIZE_MB) * 1024 * 1024, |f| f.max_bytes());
    let too_large = || file_error(format!("Use a file of at most {} MB.", max / (1024 * 1024)));
    let bad = |e: axum::extract::multipart::MultipartError| ApiError::bad_request(e.body_text());
    while let Some(mut part) = multipart.next_field().await.map_err(bad)? {
        if part.name() != Some("file") {
            continue;
        }
        let name = clean_name(part.file_name().unwrap_or("file"));
        let mut bytes: Vec<u8> = Vec::new();
        while let Some(chunk) = part.chunk().await.map_err(bad)? {
            if (bytes.len() + chunk.len()) as u64 > max {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.is_empty() {
            return Err(file_error("This file is empty."));
        }
        let mime = sniff(&bytes, &name).ok_or_else(|| {
            file_error(
                "This type of file is not allowed. Use an image, a PDF or an office document.",
            )
        })?;
        if let Some(f) = field
            && !f.accepts(mime)
        {
            return Err(file_error(format!(
                "{} does not take this type of file.",
                f.label
            )));
        }
        let place = Place {
            module: q.get("module").cloned(),
            field: q.get("field").cloned(),
            record: None,
        };
        let meta = save_for(&s.records, &org, &user.email, &name, mime, &bytes, &place).await?;
        return Ok((StatusCode::CREATED, axum::Json(meta.json())).into_response());
    }
    Err(ApiError::bad_request("Send the file in a part named file."))
}

/// May a plain member (`email`; not an owner, admin or platform admin) read file `id` of `org`? Not when it is
/// attached only to other people's records of owned modules (`Module.owner`): a file is as private as the records
/// holding it. A file that a record they can see holds (one of a module without an owner, or their own), or that
/// no owned record holds, stays readable to every member of the organization.
pub async fn member_may_read(
    records: &crate::records::Records,
    org: &str,
    id: &str,
    email: &str,
) -> Result<bool, mongodb::error::Error> {
    let mut held_by_others = match crate::media::reader(records, org, id, email).await? {
        Some(true) => return Ok(true),
        Some(false) => true,
        None => false,
    };
    for m in &records.def_for(org).modules {
        for f in m
            .fields
            .iter()
            .filter(|f| f.kind == crate::def::FieldType::File)
        {
            let path = format!("values.{}.id", f.key);
            let coll = records.coll(&m.id);
            let Some(owner) = &m.owner else {
                if coll
                    .find_one(doc! { "orgId": org, path.as_str(): id })
                    .await?
                    .is_some()
                {
                    return Ok(true);
                }
                continue;
            };
            let owner_path = format!("values.{owner}");
            if coll
                .find_one(doc! { "orgId": org, path.as_str(): id, owner_path.as_str(): email })
                .await?
                .is_some()
            {
                return Ok(true);
            }
            if !held_by_others
                && coll
                    .find_one(doc! { "orgId": org, path.as_str(): id })
                    .await?
                    .is_some()
            {
                held_by_others = true;
            }
        }
    }
    Ok(!held_by_others)
}

/// Does a record of one of `modules` hold file `id`?
async fn held_in(
    records: &crate::records::Records,
    org: &str,
    id: &str,
    modules: &[String],
) -> Result<bool, mongodb::error::Error> {
    let all = records
        .def
        .modules
        .iter()
        .filter(|m| modules.contains(&m.id));
    for m in all {
        let files = m.fields.iter();
        for f in files.filter(|f| f.kind == crate::def::FieldType::File) {
            let holds = doc! { "orgId": org, format!("values.{}.id", f.key): id };
            if records.coll(&m.id).find_one(holds).await?.is_some() {
                return Ok(true);
            }
        }
    }
    crate::media::held_in(&records.db, org, id, modules).await
}

/// `GET /api/o/:org/files/:id`: the file, to members of the organization it belongs to; a file on records of an
/// owned module only to those records' owners, the organization's owners and admins, and platform admins.
pub async fn download(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (user, access) = s.org(&headers, &org).await?;
    let missing = || ApiError::not_found("This file does not exist.");
    if !is_id(&id) {
        return Err(missing());
    }
    let limited = crate::http::limited(&user, &access);
    if limited && !member_may_read(&s.records, &org, &id, &user.email).await? {
        return Err(missing());
    }
    if let Some(open) = crate::access::modules(&s.records, &user, &org).await?
        && !held_in(&s.records, &org, &id, &open).await?
    {
        return Err(missing());
    }
    // Owners and admins decide about a picture that is held back, so they see it.
    let one = std::slice::from_ref(&id);
    let found = if limited {
        lookup(&s.records.db, &org, one).await?
    } else {
        any(&s.records.db, &org, one).await?
    }
    .remove(&id);
    let meta = found.ok_or_else(missing)?;
    let reader = bucket(&s.records.db)
        .open_download_stream(Bson::String(id))
        .await?;
    let stream = futures::stream::try_unfold(reader, |mut r| async move {
        let mut buf = vec![0_u8; 64 * 1024];
        let n = r.read(&mut buf).await?;
        if n == 0 {
            return Ok::<_, std::io::Error>(None);
        }
        buf.truncate(n);
        Ok(Some((Bytes::from(buf), r)))
    });
    let mut res = Body::from_stream(stream).into_response();
    let h = res.headers_mut();
    let value = |v: &str| {
        HeaderValue::from_str(v).unwrap_or(HeaderValue::from_static("application/octet-stream"))
    };
    h.insert(header::CONTENT_TYPE, value(&meta.mime));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(meta.size));
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&content_disposition(&meta.mime, &meta.name))
            .unwrap_or(HeaderValue::from_static("attachment")),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // A stored file never runs scripts here; images and PDFs still display.
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(if meta.mime == "application/pdf" {
            "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; object-src 'self'"
        } else {
            "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; sandbox"
        }),
    );
    Ok(res)
}

/// A stored file of the organization, whole: for small ones (a logo), never to answer a download.
pub async fn bytes(db: &Database, org: &str, id: &str) -> ApiResult<Option<(FileMeta, Vec<u8>)>> {
    let id = id.to_owned();
    let Some(meta) = lookup(db, org, std::slice::from_ref(&id))
        .await?
        .remove(&id)
    else {
        return Ok(None);
    };
    Ok(Some((meta, read(db, &id).await?)))
}

/// The bytes of a small stored file.
pub(crate) async fn read(db: &Database, id: &str) -> ApiResult<Vec<u8>> {
    let mut out = Vec::new();
    let mut reader = bucket(db)
        .open_download_stream(Bson::String(id.to_owned()))
        .await?;
    let read = reader.read_to_end(&mut out).await;
    read.map_err(|e| ApiError::internal(&e))?;
    Ok(out)
}

/// Bytes made just now (a PDF) as a file to save. Never cached: the next one may say something else.
pub fn made(name: &str, mime: &str, bytes: Vec<u8>) -> Response {
    let value = |v: &str| {
        HeaderValue::from_str(v).unwrap_or(HeaderValue::from_static("application/octet-stream"))
    };
    let named = content_disposition("application/octet-stream", name);
    (
        [
            (header::CONTENT_TYPE, value(mime)),
            (header::CONTENT_DISPOSITION, value(&named)),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_magic_bytes() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n....", "a.jpg"), Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0], "x"), Some("image/jpeg"));
        assert_eq!(sniff(b"GIF89a....", "x"), Some("image/gif"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 ", "x"), Some("image/webp"));
        assert_eq!(sniff(b"%PDF-1.7\n", "x.png"), Some("application/pdf"));
        let docx = b"PK\x03\x04....[Content_Types].xml....word/document.xml";
        assert_eq!(sniff(docx, "letter.docx"), Some(DOCX));
        assert_eq!(
            sniff(b"PK\x03\x04[Content_Types].xml xl/workbook.xml", "x"),
            Some(XLSX)
        );
        assert_eq!(
            sniff(b"PK\x03\x04[Content_Types].xml ppt/slides", "x"),
            Some(PPTX)
        );
        assert_eq!(sniff(b"PK\x03\x04 a plain zip", "x.docx"), None);
        let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0];
        assert_eq!(sniff(&ole, "old.XLS"), Some("application/vnd.ms-excel"));
        assert_eq!(sniff(&ole, "old.exe"), None);
        assert_eq!(sniff(b"a,b\n1,2\n", "rows.csv"), Some("text/csv"));
        assert_eq!(sniff(b"hello", "notes.txt"), Some("text/plain"));
        assert_eq!(sniff(b"hello\0", "notes.txt"), None);
        assert_eq!(sniff(b"<svg onload=alert(1)>", "x.svg"), None);
        assert_eq!(sniff(b"<html><script>", "page.html"), None);
        assert_eq!(
            sniff(b"MZ\x90\0", "setup.pdf"),
            None,
            "the name never decides alone"
        );
        assert_eq!(sniff(b"", "x.txt"), None);
    }

    #[test]
    fn sniffs_videos_but_not_their_sounds_and_pictures() {
        let of = |b: &[u8]| sniff(b, "x.mp4");
        assert_eq!(of(b"\0\0\0\x18ftypisom\0\0"), Some("video/mp4"));
        assert_eq!(of(b"\0\0\0\x14ftypqt  \0\0"), Some("video/quicktime"));
        assert_eq!(of(b"\0\0\0\x18ftypM4A \0\0"), None);
        assert_eq!(of(b"\0\0\0\x18ftypavif\0\0"), None);
        assert_eq!(of(b"\0\0\0\x18ftyp"), None);
        let webm = b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm";
        assert_eq!(of(webm), Some("video/webm"));
        assert_eq!(of(b"\x1a\x45\xdf\xa3\x42\x82\x88matroska"), None);
        assert!(VIDEO_TYPES.iter().all(|t| !KNOWN_TYPES.contains(t)));
    }

    #[test]
    fn reads_an_images_size_from_its_header() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 0, 80, 8, 6]);
        assert_eq!(dimensions(&png), Some((256, 80)));
        assert_eq!(dimensions(&png[..20]), None, "cut short");
        assert_eq!(dimensions(b"GIF89a\x0A\0\x05\0"), Some((10, 5)));
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xFF, 0xC2, 0, 17, 8, 0, 30, 0, 40, 3,
        ];
        assert_eq!(dimensions(&jpeg), Some((40, 30)));
        assert_eq!(dimensions(&[0xFF, 0xD8, 0, 0]), None);
        let webp = |kind: &[u8], rest: &[u8]| {
            let mut b = b"RIFF\0\0\0\0WEBP".to_vec();
            b.extend(kind);
            b.extend([0; 4]);
            b.extend(rest);
            b
        };
        assert_eq!(
            dimensions(&webp(b"VP8X", &[0, 0, 0, 0, 99, 0, 0, 49, 0, 0])),
            Some((100, 50))
        );
        assert_eq!(
            dimensions(&webp(b"VP8 ", &[0, 0, 0, 0x9D, 1, 0x2A, 64, 0, 32, 0])),
            Some((64, 32))
        );
        // 14 bits of width - 1, then 14 of height - 1.
        let bits: u32 = 63 | (31 << 14);
        let mut lossless = vec![0x2F];
        lossless.extend(bits.to_le_bytes());
        assert_eq!(dimensions(&webp(b"VP8L", &lossless)), Some((64, 32)));
        assert_eq!(dimensions(&webp(b"ALPH", &[])), None);
        assert_eq!(dimensions(b"%PDF-1.7"), None);
    }

    #[test]
    fn matches_accept_lists() {
        assert!(mime_matches("image/*", "image/png"));
        assert!(!mime_matches("image/*", "imagex/png"));
        assert!(!mime_matches("image/*", "application/pdf"));
        assert!(mime_matches("application/pdf", "application/pdf"));
        assert!(!mime_matches("application/*", "image/png"));
        for t in KNOWN_TYPES {
            assert!(t.contains('/'));
        }
    }

    #[test]
    fn cleans_names_and_builds_headers() {
        assert_eq!(clean_name("C:\\Users\\a\\report.pdf"), "report.pdf");
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("a\nb\u{0}.txt"), "ab.txt");
        assert_eq!(clean_name("  "), "file");
        assert_eq!(clean_name(".."), "file");
        assert_eq!(clean_name(&"x".repeat(300)).len(), 200);
        assert_eq!(
            content_disposition("image/png", "logo.png"),
            "inline; filename=\"logo.png\"; filename*=UTF-8''logo.png"
        );
        assert_eq!(
            content_disposition("text/csv", "Ré\"port.csv"),
            "attachment; filename=\"R__port.csv\"; filename*=UTF-8''R%C3%A9%22port.csv"
        );
        assert!(inline("application/pdf") && !inline(DOCX));
    }
}
