//! Where a reel's media comes from: the files of the Uploads library (kept here as Uploads tells about them), stock
//! photos and videos asked for through Integrations, and a web address of a file.

use super::timeline::Source;
use crate::common::{fields, refuse};
use crate::util::now_ms;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::lookups::Lookup;
use portal_engine::records::Records;
use serde_json::{Value, json};
use url::Url;

/// The files of the Uploads library, as it told about them.
pub const LIBRARY: &str = "_reel_library";
const PAGE: i64 = 48;
const WORDS: usize = 200;

pub fn bindings() -> [String; 4] {
    let [a, b, c] = ["created", "updated", "deleted"].map(|a| format!("uploads.files.{a}"));
    // Integrations' answers to what the studio asked it to make (`made.rs`).
    [a, b, c, portal_engine::asks::HEARD.to_owned()]
}

fn key(org: &str, id: &str) -> String {
    format!("{org}:{id}")
}

/// Keeps Uploads' word about a file. False when the event is not about the library.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    if ev.kind == portal_engine::asks::HEARD {
        super::made::LINE
            .heard(records, ev)
            .await
            .map_err(|e| portal_engine::error::ApiError::internal(&e))?;
        return Ok(true);
    }
    let Some(action) = ev.kind.strip_prefix("uploads.files.") else {
        return Ok(false);
    };
    let Some(id) = ev.data["id"].as_str() else {
        return Ok(true);
    };
    let coll = records.db.collection::<Document>(LIBRARY);
    let which = doc! { "_id": key(&ev.org_id, id) };
    if action == "deleted" {
        coll.delete_one(which).await?;
        return Ok(true);
    }
    let v = &ev.data["values"];
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let url = text("url");
    if !url.starts_with("https://") {
        return Ok(true);
    }
    let name = text("name");
    let name = if name.is_empty() {
        ev.data["title"].as_str().unwrap_or_default().to_owned()
    } else {
        name
    };
    let set = doc! {
        "orgId": &ev.org_id, "id": id, "name": name, "mime": text("mime"), "url": url,
        "size": v["size"].as_i64().unwrap_or(0), "width": v["width"].as_i64().unwrap_or(0),
        "height": v["height"].as_i64().unwrap_or(0), "at": now_ms(),
    };
    coll.replace_one(which, set).upsert(true).await?;
    Ok(true)
}

/// A file as a clip takes it.
fn upload(d: &Document) -> Value {
    let mime = d.get_str("mime").unwrap_or_default();
    let url = d.get_str("url").unwrap_or_default();
    let thumb = if mime.starts_with("image/") { url } else { "" };
    json!({
        "id": d.get_str("id").unwrap_or_default(), "width": d.get_i64("width").unwrap_or(0), "height": d.get_i64("height").unwrap_or(0),
        "size": d.get_i64("size").unwrap_or(0),
        "source": { "kind": "upload", "url": url, "name": d.get_str("name").unwrap_or_default(), "mime": mime, "thumb": thumb, "ms": 0 },
    })
}

fn escape(q: &str) -> String {
    let mut out = String::new();
    for c in q.chars() {
        if "\\^$.|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The library's pictures, videos or sounds, newest first, 48 a page.
pub async fn files(
    records: &Records,
    org: &str,
    kind: &str,
    q: &str,
    page: i64,
) -> ApiResult<Value> {
    let mut which = doc! { "orgId": org };
    match kind {
        "image" | "video" | "audio" => {
            which.insert("mime", doc! { "$regex": format!("^{kind}/") });
        }
        "" => {}
        _ => return Err(fields(&[("kind", "Pick picture, video or sound")])),
    }
    let q: String = q.trim().chars().take(WORDS).collect();
    if !q.is_empty() {
        which.insert("name", doc! { "$regex": escape(&q), "$options": "i" });
    }
    let coll = records.db.collection::<Document>(LIBRARY);
    let total = coll.count_documents(which.clone()).await?;
    let page = page.max(1);
    let rows: Vec<Document> = coll
        .find(which)
        .sort(doc! { "at": -1, "_id": 1 })
        .skip(u64::try_from((page - 1) * PAGE).unwrap_or(0))
        .limit(PAGE)
        .await?
        .try_collect()
        .await?;
    let any = coll.count_documents(doc! { "orgId": org }).await? > 0;
    Ok(
        json!({ "items": rows.iter().map(upload).collect::<Vec<_>>(), "total": total, "page": page, "pageSize": PAGE, "told": any }),
    )
}

fn mime_of(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        _ => return None,
    })
}

/// A file somewhere on the web, to use as it is: only its address is kept.
pub fn from_url(raw: &str, name: &str) -> ApiResult<Source> {
    let bad = |why: &str| Err(fields(&[("url", why)]));
    let Ok(u) = Url::parse(raw.trim()) else {
        return bad("Give the address of the file, starting with https://");
    };
    if u.scheme() != "https"
        || u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return bad("Give the address of the file, starting with https://");
    }
    let Some(mime) = mime_of(u.path()) else {
        return bad(
            "Give the address of a picture, video or sound file (jpg, png, webp, gif, mp4, webm, mov, mp3, wav or m4a)",
        );
    };
    let file = u.path().rsplit('/').next().unwrap_or_default();
    let name: String = if name.trim().is_empty() {
        file.to_owned()
    } else {
        name.trim().to_owned()
    };
    Ok(Source {
        kind: "url".into(),
        url: u.to_string(),
        name: name.chars().take(120).collect(),
        mime: mime.into(),
        thumb: if mime.starts_with("image/") {
            u.to_string()
        } else {
            String::new()
        },
        ms: 0,
    })
}

/// Stock pictures or videos for some words, through whatever Integrations has connected.
pub async fn stock(
    records: &Records,
    org: &str,
    query: &str,
    kind: &str,
    by: &str,
) -> ApiResult<Value> {
    let lookup = match kind {
        "photos" => "stock-photos",
        "videos" => "stock-videos",
        _ => return Err(fields(&[("kind", "Pick photos or videos")])),
    };
    let query = query.trim();
    if query.is_empty() || query.chars().count() > WORDS {
        return Err(fields(&[(
            "query",
            "Say what you look for, in up to 200 characters",
        )]));
    }
    let lookups = records.lookups();
    if !lookups.available(org).await.contains(lookup) {
        return Err(refuse(
            "No stock media service is connected. Connect one in Integrations first.",
        ));
    }
    let found = lookups
        .ask(org, Lookup::new(lookup, query).limit(20).by(by))
        .await
        .map_err(|e| ApiError::new(axum::http::StatusCode::BAD_GATEWAY, e.message))?;
    let items: Vec<Value> = found["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let url = i["url"].as_str().filter(|u| u.starts_with("https://"))?;
            let video = kind == "videos";
            let mime = mime_of(url).unwrap_or(if video { "video/mp4" } else { "image/jpeg" });
            let s = |k: &str| i[k].as_str().unwrap_or_default();
            let ms = (i["seconds"].as_f64().unwrap_or(0.0).max(0.0) * 1000.0) as i64;
            Some(json!({
                "title": s("title"), "author": s("author"), "license": s("license"), "link": s("link"),
                "source": { "kind": "stock", "url": url, "name": s("title"), "mime": mime, "thumb": s("thumb"), "ms": ms },
            }))
        })
        .collect();
    Ok(json!({ "items": items }))
}
