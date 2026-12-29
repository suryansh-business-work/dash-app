//! Reading a file's bytes: for a signed-in person (a download is counted and remembered) and for anyone with the
//! address of a public file. Answers `Range` requests, which players need.

use crate::library::{find, missing};
use crate::model::{FileRow, Viewer, previews};
use crate::store::{self, Entry};
use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mongodb::bson::{Bson, DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::content_disposition;
use portal_engine::records::Records;

/// A `Range: bytes=…` header for something `size` long: the first and last byte asked for.
fn range(header: Option<&str>, size: i64) -> Result<Option<(i64, i64)>, ()> {
    let Some(spec) = header.and_then(|h| h.strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Several ranges at once: the whole file answers that too.
    if spec.contains(',') {
        return Ok(None);
    }
    let (a, b) = spec.split_once('-').ok_or(())?;
    let (from, to) = match (a.trim().parse::<i64>(), b.trim().parse::<i64>()) {
        (Ok(from), Ok(to)) => (from, to.min(size - 1)),
        (Ok(from), Err(_)) => (from, size - 1),
        (Err(_), Ok(last)) => ((size - last).max(0), size - 1),
        _ => return Err(()),
    };
    if from > to {
        return Err(());
    }
    Ok(Some((from, to)))
}

/// A file somebody uploaded never runs anything here. Browsers show a PDF only outside a sandbox.
fn csp(mime: &str) -> &'static str {
    if mime == "application/pdf" {
        "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; object-src 'self'"
    } else {
        "default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'; sandbox"
    }
}

struct Content<'a> {
    name: &'a str,
    blob: &'a str,
    mime: &'a str,
    size: i64,
}

/// The whole file or the range asked for. `save` downloads it instead of showing it.
async fn send(
    records: &Records,
    c: &Content<'_>,
    asked: Option<&str>,
    save: bool,
    cache: &'static str,
) -> ApiResult<Response> {
    let Ok(part) = range(asked, c.size) else {
        let all = format!("bytes */{}", c.size);
        return Ok((
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(header::CONTENT_RANGE, all)],
        )
            .into_response());
    };
    let (from, to) = part.unwrap_or((0, c.size - 1));
    let mut res = Response::new(Body::from_stream(
        store::read(&records.db, c.blob, from, to).await?,
    ));
    if part.is_some() {
        *res.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    let attach = content_disposition("application/octet-stream", c.name);
    let disposition = if !save && previews(c.mime) {
        attach.replacen("attachment", "inline", 1)
    } else {
        attach
    };
    let mut put = |k: header::HeaderName, v: &str| {
        if let Ok(v) = HeaderValue::from_str(v) {
            res.headers_mut().insert(k, v);
        }
    };
    put(header::CONTENT_DISPOSITION, &disposition);
    put(header::CONTENT_TYPE, c.mime);
    put(header::CONTENT_LENGTH, &(to - from + 1).to_string());
    put(header::ACCEPT_RANGES, "bytes");
    put(header::CACHE_CONTROL, cache);
    put(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    put(header::CONTENT_SECURITY_POLICY, csp(c.mime));
    if part.is_some() {
        put(
            header::CONTENT_RANGE,
            &format!("bytes {from}-{to}/{}", c.size),
        );
    }
    Ok(res)
}

fn latest<'a>(f: &'a FileRow, blob: &'a str) -> Content<'a> {
    Content {
        name: &f.name,
        blob,
        mime: &f.mime,
        size: f.size,
    }
}

/// How a person opens a file: an older version of it, a part of it, as a download.
#[derive(Debug, Default)]
pub struct Open<'a> {
    pub version: Option<i64>,
    pub range: Option<&'a str>,
    pub save: bool,
    /// A person asked to see it (not a small picture in a list): its history says so, once a day.
    pub look: bool,
}

/// The bytes of a file of the library, for someone who may see it.
pub async fn open(
    records: &Records,
    org: &str,
    id: &str,
    how: &Open<'_>,
    who: &Viewer,
) -> ApiResult<Response> {
    let f = find(records, org, id, who).await?;
    let blob = f.blob.as_deref().ok_or_else(|| {
        ApiError::bad_request(format!(
            "This file is kept by another portal ({}). Open it there.",
            f.portal
        ))
    })?;
    if f.deleted_at.is_some() && !who.changes(&f) {
        return Err(missing());
    }
    let old = how.version.filter(|n| *n != f.version);
    let c = match old {
        None => latest(&f, blob),
        Some(n) => f
            .versions
            .iter()
            .find(|v| v.n == n)
            .map(|v| Content {
                name: &f.name,
                blob: &v.blob,
                mime: &v.mime,
                size: v.size,
            })
            .ok_or_else(|| ApiError::not_found("This version is not kept any more."))?,
    };
    let res = send(records, &c, how.range, how.save, "private, no-cache").await?;
    if how.save {
        store::files(&records.db)
            .update_one(doc! { "_id": id }, doc! { "$inc": { "downloads": 1_i64 } })
            .await?;
        let mut e = Entry::new("downloaded", &who.email);
        if let Some(n) = old {
            e = e.detail(format!("Version {n}"));
        }
        store::note(&records.db, org, id, e).await?;
    } else if how.look && f.owner != who.email {
        store::note_daily(&records.db, org, id, Entry::new("opened", &who.email)).await?;
    }
    Ok(res)
}

/// A small file of the library in memory, for a tool call.
pub async fn whole(
    records: &Records,
    org: &str,
    id: &str,
    most: usize,
    who: &Viewer,
) -> ApiResult<(FileRow, Vec<u8>)> {
    let f = find(records, org, id, who).await?;
    let Some(blob) = f.blob.clone().filter(|_| f.deleted_at.is_none()) else {
        return Err(ApiError::bad_request(
            "Only live files of the library can be read here. Other portals keep their own files.",
        ));
    };
    if usize::try_from(f.size).map_or(true, |n| n > most) {
        return Err(ApiError::bad_request("This file is larger than 4 MB."));
    }
    let bytes = store::read_all(&records.db, &blob, 0, f.size - 1).await?;
    Ok((f, bytes))
}

/// The bytes of one version of a file, for the copy in the Drive.
pub async fn copied(records: &Records, f: &FileRow, blob: &str) -> ApiResult<Response> {
    send(records, &latest(f, blob), None, true, "no-store").await
}

/// A file at an address that a social network fetches it at; a player or network may ask for a part.
pub async fn fetched(
    records: &Records,
    f: &FileRow,
    blob: &str,
    asked: Option<&str>,
) -> ApiResult<Response> {
    send(records, &latest(f, blob), asked, false, "no-store").await
}

/// A public file, by the key in its address, until the day that address ends.
pub async fn public(records: &Records, key: &str, asked: Option<&str>) -> ApiResult<Response> {
    let f = store::files(&records.db)
        .find_one(doc! {
            "publicKey": key, "visibility": "public", "publicUntil": { "$gt": DateTime::now() }, "deletedAt": Bson::Null,
        })
        .await?
        .ok_or_else(missing)?;
    let blob = f.blob.as_deref().ok_or_else(missing)?;
    let c = latest(&f, blob);
    // Kept in no cache: an address somebody took back is gone at once.
    let mut res = send(records, &c, asked, false, "no-store").await?;
    res.headers_mut()
        .insert("x-robots-tag", HeaderValue::from_static("noindex"));
    // A player asks for one part after another: only the first counts.
    if asked.is_none_or(|r| r.starts_with("bytes=0-")) {
        store::files(&records.db)
            .update_one(
                doc! { "_id": &f.id },
                doc! { "$inc": { "publicOpens": 1_i64 } },
            )
            .await?;
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::range;

    #[test]
    fn ranges_are_read_as_players_send_them() {
        assert_eq!(range(None, 100), Ok(None));
        assert_eq!(range(Some("bytes=0-"), 100), Ok(Some((0, 99))));
        assert_eq!(range(Some("bytes=10-19"), 100), Ok(Some((10, 19))));
        assert_eq!(range(Some("bytes=90-500"), 100), Ok(Some((90, 99))));
        assert_eq!(range(Some("bytes=-5"), 100), Ok(Some((95, 99))));
        assert_eq!(range(Some("bytes=0-1,5-6"), 100), Ok(None));
        assert_eq!(range(Some("bytes=100-"), 100), Err(()));
        assert_eq!(range(Some("bytes=x"), 100), Err(()));
        assert_eq!(range(Some("bytes=a-b"), 100), Err(()));
    }
}
