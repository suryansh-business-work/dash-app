//! Files a portal keeps for itself rather than in a record's `file` field: a voiceover made for a reel, a recording
//! to write down. Any type is kept (sound and video too), in a GridFS bucket of its own (`_blobs`) that the hourly
//! sweep of record files never touches: a file stays until its portal removes it.
//!
//! The portal decides who may read one and answers with [`respond`], which serves ranges so players can seek. When a
//! provider has to fetch one (Integrations sends a recording to be written down), [`share`] gives an address token
//! that ends; [`shared`] reads the file by it.

use crate::files::clean_name;
use crate::seal::token;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures::{AsyncReadExt, AsyncWriteExt};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::gridfs::GridFsBucket;
use mongodb::options::GridFsBucketOptions;
use mongodb::{Collection, Database, IndexModel};
use serde_json::{Value, json};
use std::time::Duration;

pub const BUCKET: &str = "_blobs";
/// The largest file a portal keeps here: what a request may carry.
pub const MAX_BYTES: usize = 25 * 1024 * 1024;
const TOKEN_LEN: usize = 32;

/// One kept file. `kind` says what the portal keeps it for (`voice`, `recording` ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blob {
    pub id: String,
    pub org: String,
    pub kind: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub by: String,
}

impl Blob {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "kind": self.kind, "name": self.name, "mime": self.mime, "size": self.size })
    }

    fn from_doc(d: &Document) -> Option<Self> {
        let meta = d.get_document("metadata").ok()?;
        let text = |k: &str| meta.get_str(k).unwrap_or_default().to_owned();
        #[allow(clippy::cast_sign_loss)]
        let size = match d.get("length") {
            Some(Bson::Int64(n)) => *n as u64,
            Some(Bson::Int32(n)) => *n as u64,
            _ => 0,
        };
        Some(Self {
            id: d.get_str("_id").ok()?.to_owned(),
            org: text("orgId"),
            kind: text("kind"),
            name: d.get_str("filename").unwrap_or("file").to_owned(),
            mime: text("mime"),
            size,
            by: text("by"),
        })
    }
}

fn bucket(db: &Database) -> GridFsBucket {
    let options = GridFsBucketOptions::builder()
        .bucket_name(BUCKET.to_owned())
        .build();
    db.gridfs_bucket(options)
}

fn files(db: &Database) -> Collection<Document> {
    db.collection(&format!("{BUCKET}.files"))
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    files(db)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "metadata.orgId": 1, "metadata.kind": 1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "metadata.token": 1 })
                .build(),
        ])
        .await?;
    Ok(())
}

/// Keeps `bytes` for `org`. The name is cleaned; the type is the portal's word.
pub async fn put(
    db: &Database,
    org: &str,
    kind: &str,
    name: &str,
    mime: &str,
    bytes: &[u8],
    by: &str,
) -> mongodb::error::Result<Blob> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let name = clean_name(name);
    let metadata = doc! { "orgId": org, "kind": kind, "mime": mime, "by": by };
    let mut up = bucket(db)
        .open_upload_stream(&name)
        .id(Bson::String(id.clone()))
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
    Ok(Blob {
        id,
        org: org.to_owned(),
        kind: kind.to_owned(),
        name,
        mime: mime.to_owned(),
        size: bytes.len() as u64,
        by: by.to_owned(),
    })
}

/// What is known of one file of the organization.
pub async fn meta(db: &Database, org: &str, id: &str) -> mongodb::error::Result<Option<Blob>> {
    let d = files(db)
        .find_one(doc! { "_id": id, "metadata.orgId": org })
        .await?;
    Ok(d.as_ref().and_then(Blob::from_doc))
}

async fn bytes_of(db: &Database, id: &str) -> mongodb::error::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut reader = bucket(db)
        .open_download_stream(Bson::String(id.to_owned()))
        .await?;
    reader
        .read_to_end(&mut out)
        .await
        .map_err(|e| mongodb::error::Error::custom(e.to_string()))?;
    Ok(out)
}

/// One file of the organization with its bytes.
pub async fn read(
    db: &Database,
    org: &str,
    id: &str,
) -> mongodb::error::Result<Option<(Blob, Vec<u8>)>> {
    let Some(b) = meta(db, org, id).await? else {
        return Ok(None);
    };
    let bytes = bytes_of(db, &b.id).await?;
    Ok(Some((b, bytes)))
}

/// Removes one file of the organization; false when it was not there.
pub async fn remove(db: &Database, org: &str, id: &str) -> mongodb::error::Result<bool> {
    if meta(db, org, id).await?.is_none() {
        return Ok(false);
    }
    match bucket(db).delete(Bson::String(id.to_owned())).await {
        Ok(()) => Ok(true),
        Err(e) if matches!(*e.kind, mongodb::error::ErrorKind::GridFs(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// A token that reads the file without signing in until `ttl` has passed; `None` when there is no such file.
/// Sharing again gives a new token and the old one stops.
pub async fn share(
    db: &Database,
    org: &str,
    id: &str,
    ttl: Duration,
) -> mongodb::error::Result<Option<String>> {
    // 24 random bytes are 32 characters.
    let t = token(24);
    let ms = i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX / 2);
    let until = DateTime::from_millis(DateTime::now().timestamp_millis().saturating_add(ms));
    let done = files(db)
        .update_one(
            doc! { "_id": id, "metadata.orgId": org },
            doc! { "$set": { "metadata.token": &t, "metadata.until": until } },
        )
        .await?;
    Ok((done.matched_count == 1).then_some(t))
}

/// The file a token was given for, while the token lasts.
pub async fn shared(db: &Database, t: &str) -> mongodb::error::Result<Option<(Blob, Vec<u8>)>> {
    if t.len() != TOKEN_LEN
        || !t
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Ok(None);
    }
    let found = files(db)
        .find_one(doc! { "metadata.token": t, "metadata.until": { "$gt": DateTime::now() } })
        .await?;
    let Some(b) = found.as_ref().and_then(Blob::from_doc) else {
        return Ok(None);
    };
    let bytes = bytes_of(db, &b.id).await?;
    Ok(Some((b, bytes)))
}

/// The part of `size` bytes a `Range` header asks for: `Some(None)` for one that cannot be served.
fn range(headers: &HeaderMap, size: u64) -> Option<Option<(u64, u64)>> {
    let asked = headers.get(header::RANGE)?.to_str().ok()?;
    let Some(spec) = asked.trim().strip_prefix("bytes=") else {
        return Some(None);
    };
    if spec.contains(',') || size == 0 {
        return Some(None);
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let part = match (a.parse::<u64>().ok(), b.parse::<u64>().ok()) {
        (Some(start), Some(end)) if start <= end && start < size => {
            Some((start, end.min(size - 1)))
        }
        (Some(start), None) if b.is_empty() && start < size => Some((start, size - 1)),
        (None, Some(last)) if a.is_empty() && last > 0 => {
            Some((size.saturating_sub(last), size - 1))
        }
        _ => None,
    };
    Some(part)
}

/// The file as an answer: inline, never run (`nosniff`, a sandbox), and in parts when a player asks for a range.
pub fn respond(b: &Blob, bytes: Vec<u8>, headers: &HeaderMap) -> Response {
    let size = bytes.len() as u64;
    let (status, body, part) = match range(headers, size) {
        None => (StatusCode::OK, bytes, None),
        Some(None) => (StatusCode::RANGE_NOT_SATISFIABLE, Vec::new(), None),
        Some(Some((start, end))) => {
            #[allow(clippy::cast_possible_truncation)]
            let slice = bytes[start as usize..=end as usize].to_vec();
            (StatusCode::PARTIAL_CONTENT, slice, Some((start, end)))
        }
    };
    let length = body.len();
    let mut res = (status, Body::from(body)).into_response();
    let h = res.headers_mut();
    let value = |v: &str| HeaderValue::from_str(v).unwrap_or(HeaderValue::from_static("x"));
    let mime = HeaderValue::from_str(&b.mime)
        .unwrap_or(HeaderValue::from_static("application/octet-stream"));
    h.insert(header::CONTENT_TYPE, mime);
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    match (status, part) {
        (StatusCode::PARTIAL_CONTENT, Some((start, end))) => {
            h.insert(
                header::CONTENT_RANGE,
                value(&format!("bytes {start}-{end}/{size}")),
            );
        }
        (StatusCode::RANGE_NOT_SATISFIABLE, _) => {
            h.insert(header::CONTENT_RANGE, value(&format!("bytes */{size}")));
        }
        _ => {}
    }
    let named = crate::files::content_disposition("image/x", &b.name);
    h.insert(header::CONTENT_DISPOSITION, value(&named));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; media-src 'self'; img-src 'self'; sandbox"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(r: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::RANGE, HeaderValue::from_str(r).unwrap());
        h
    }

    #[test]
    fn ranges_are_read_as_players_ask_them() {
        assert_eq!(range(&HeaderMap::new(), 10), None);
        assert_eq!(range(&asked("bytes=2-4"), 10), Some(Some((2, 4))));
        assert_eq!(range(&asked("bytes=2-40"), 10), Some(Some((2, 9))));
        assert_eq!(range(&asked("bytes=7-"), 10), Some(Some((7, 9))));
        assert_eq!(range(&asked("bytes=-3"), 10), Some(Some((7, 9))));
        assert_eq!(range(&asked("bytes=-30"), 10), Some(Some((0, 9))));
        for bad in [
            "bytes=5-2",
            "bytes=10-",
            "bytes=1-2,4-5",
            "items=1-2",
            "bytes=x-y",
            "bytes=-0",
        ] {
            assert_eq!(range(&asked(bad), 10), Some(None), "{bad}");
        }
        assert_eq!(range(&asked("bytes=0-1"), 0), Some(None));
        assert_eq!(range(&asked("bytes=12"), 10), None);
    }

    #[tokio::test]
    async fn answers_whole_files_and_parts() {
        let b = Blob {
            id: "b1".into(),
            org: "o".into(),
            kind: "voice".into(),
            name: "voice \"one\".mp3".into(),
            mime: "audio/mpeg".into(),
            size: 10,
            by: "a@b.co".into(),
        };
        assert_eq!(b.json()["kind"], "voice");
        let whole = respond(&b, b"0123456789".to_vec(), &HeaderMap::new());
        assert_eq!(whole.status(), StatusCode::OK);
        let h = whole.headers();
        assert_eq!(h[header::CONTENT_TYPE], "audio/mpeg");
        assert_eq!(h[header::ACCEPT_RANGES], "bytes");
        assert!(
            h[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .starts_with("inline; filename=\"voice _one_.mp3\"")
        );
        assert!(
            h[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("sandbox")
        );
        let part = respond(&b, b"0123456789".to_vec(), &asked("bytes=2-4"));
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 2-4/10");
        assert_eq!(part.headers()[header::CONTENT_LENGTH], "3");
        let body = axum::body::to_bytes(part.into_body(), 100).await.unwrap();
        assert_eq!(&body[..], b"234");
        let none = respond(&b, b"0123456789".to_vec(), &asked("bytes=20-"));
        assert_eq!(none.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(none.headers()[header::CONTENT_RANGE], "bytes */10");
        let odd = Blob {
            mime: "bad\nmime".into(),
            ..b
        };
        let res = respond(&odd, vec![1], &HeaderMap::new());
        assert_eq!(
            res.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );
    }
}
