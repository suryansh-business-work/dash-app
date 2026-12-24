//! A stored video as a browser plays it: in the parts it asks for (`Range`), so somebody can jump ahead, and Safari
//! plays it at all. Who may see it is the caller's to decide.

use crate::error::ApiResult;
use crate::files::{self, BUCKET, VIDEO_TYPES};
use crate::records::Records;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use mongodb::bson::{Document, doc};

/// The ending of a video's address; players go by it.
pub fn ending(mime: &str) -> &'static str {
    match mime {
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        _ => "mp4",
    }
}

/// The first and last byte of `bytes=…` in a file of `size` bytes. `None`: everything (nothing was asked, or what this
/// does not read). `Some(None)`: there is no such part.
fn part(asked: Option<&str>, size: u64) -> Option<Option<(u64, u64)>> {
    let (from, to) = asked?.trim().strip_prefix("bytes=")?.split_once('-')?;
    let end = size.saturating_sub(1);
    let (from, to) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(a), Ok(b)) if a <= b => (a, b.min(end)),
        (Ok(a), Err(_)) if to.is_empty() => (a, end),
        (Err(_), Ok(last)) if from.is_empty() => {
            if last == 0 {
                return Some(None);
            }
            (size.saturating_sub(last), end)
        }
        _ => return None,
    };
    Some((from < size).then_some((from, to)))
}

/// Answers with the video `id` of `org`, or `None` when it is no video, is gone or is held back.
pub async fn play(
    records: &Records,
    org: &str,
    id: &str,
    headers: &HeaderMap,
) -> ApiResult<Option<Response>> {
    let db = &records.db;
    let found = files::lookup(db, org, &[id.to_owned()]).await?.remove(id);
    let Some(meta) = found.filter(|m| VIDEO_TYPES.contains(&m.mime.as_str())) else {
        return Ok(None);
    };
    let asked = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let asked = part(asked, meta.size);
    let (status, from, to) = match asked {
        None => (StatusCode::OK, 0, meta.size.saturating_sub(1)),
        Some(Some((from, to))) => (StatusCode::PARTIAL_CONTENT, from, to),
        Some(None) => {
            let mut none = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{}", meta.size)) {
                none.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(Some(none));
        }
    };
    let one = db
        .collection::<Document>(&format!("{BUCKET}.files"))
        .find_one(doc! { "_id": id })
        .await?;
    let chunk = one.as_ref().and_then(|d| {
        let size = d.get_i32("chunkSize").map(i64::from);
        size.or_else(|_| d.get_i64("chunkSize")).ok()
    });
    let chunk = chunk
        .and_then(|n| u64::try_from(n).ok())
        .filter(|n| *n > 0)
        .unwrap_or(255 * 1024);
    let at = |byte: u64| i64::try_from(byte / chunk).unwrap_or(i64::MAX);
    let pieces = db
        .collection::<Document>(&format!("{BUCKET}.chunks"))
        .find(doc! { "files_id": id, "n": { "$gte": at(from), "$lte": at(to) } })
        .sort(doc! { "n": 1 })
        .batch_size(4)
        .await?;
    let first = (from / chunk) * chunk;
    let cut = pieces.enumerate().map(move |(i, piece)| {
        let piece = piece.map_err(std::io::Error::other)?;
        let bytes = piece
            .get_binary_generic("data")
            .map_err(std::io::Error::other)?;
        let start = first + i as u64 * chunk;
        let within = |byte: u64| usize::try_from(byte.saturating_sub(start)).unwrap_or(usize::MAX);
        let (a, b) = (within(from), within(to + 1).min(bytes.len()));
        Ok::<_, std::io::Error>(Bytes::copy_from_slice(&bytes[a.min(b)..b]))
    });
    let mut res = (status, Body::from_stream(cut)).into_response();
    let h = res.headers_mut();
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {from}-{to}/{}", meta.size))
    {
        h.insert(header::CONTENT_RANGE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&meta.mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from((to + 1).saturating_sub(from).min(meta.size)),
    );
    for (name, value) in [
        (header::ACCEPT_RANGES, "bytes"),
        // Another file has another address.
        (header::CACHE_CONTROL, "public, max-age=86400"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; media-src 'self'; sandbox",
        ),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    Ok(Some(res))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_player_asks_for() {
        let of = |asked: &str| part(Some(asked), 100);
        assert_eq!(part(None, 100), None);
        assert_eq!(of("bytes=0-"), Some(Some((0, 99))));
        assert_eq!(of("bytes=10-19"), Some(Some((10, 19))));
        assert_eq!(of("bytes=90-500"), Some(Some((90, 99))));
        assert_eq!(of("bytes=-30"), Some(Some((70, 99))));
        assert_eq!(of("bytes=-0"), Some(None));
        assert_eq!(of("bytes=100-"), Some(None));
        for odd in ["bytes=5-2", "bytes=a-b", "items=0-1", "bytes=0-1,3-4"] {
            assert_eq!(of(odd), None, "{odd}");
        }
        assert_eq!(part(Some("bytes=0-"), 0), Some(None));
        assert_eq!(
            [
                ending("video/mp4"),
                ending("video/webm"),
                ending("video/quicktime")
            ],
            ["mp4", "webm", "mov"]
        );
    }
}
