//! Files of people who do not sign in (under /api/public/o/<org>/support/files): a screenshot with a problem report, a
//! picture with an urgent alert, a file in live chat.
//!
//! A public request holds at most 256 KB, so the browser says what it wants to send (`POST files`), sends the pieces
//! (`POST files/:upload/:n`) and ends it (`POST files/:upload/done`). Only then is the file looked at: its type is read
//! from its bytes, never from its name, and what is not allowed is gone. The answer's key puts it on one kind of form, in
//! the same organization, for two hours; a file nobody used is deleted within a day (by the engine).
//!
//! Limits: 10 files a minute and 60 a day from one address; unused files hold at most 60 MB for one address and 500 MB for
//! one organization. The address itself is not kept, only its hash.

use crate::help;
use crate::routes::{field_error, refuse};
use crate::rules::{Settings, now_ms};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, Bson, DateTime, Document, doc};
use mongodb::options::{IndexOptions, ReturnDocument};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use portal_engine::seal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const UPLOADS: &str = "_visitor_uploads";
const PARTS: &str = "_visitor_upload_parts";
/// The most one piece holds.
pub const PART_BYTES: i64 = 200 * 1024;
pub const MAX_MB: i64 = 10;
const MAX_BYTES: i64 = MAX_MB * 1024 * 1024;
/// How long a file may wait for its form.
const VALID_MS: i64 = 2 * 3_600_000;
/// How long it counts: until the engine has deleted a file nobody used.
const COUNTS_MS: i64 = 26 * 3_600_000;
const MINE_BYTES: i64 = 60 * 1024 * 1024;
const ORG_BYTES: i64 = 500 * 1024 * 1024;
const BEGIN: Limit = Limit::per_minute(10, 300);
const A_DAY: Limit = Limit {
    per_ip: 60,
    per_org: 5_000,
    window: Duration::from_secs(86_400),
};
const PIECES: Limit = Limit::per_minute(300, 6_000);

/// The form a file is for; it can be put on no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Problem,
    Sos,
    Chat,
}

impl Purpose {
    fn id(self) -> &'static str {
        match self {
            Self::Problem => "problem",
            Self::Sos => "sos",
            Self::Chat => "chat",
        }
    }

    fn offered(self, s: &Settings) -> bool {
        match self {
            Self::Problem => s.problem.screenshots,
            Self::Sos | Self::Chat => s.offers(self.id()),
        }
    }

    /// What a file is, when it may be kept for this; else what to tell the person.
    fn judge(self, bytes: &[u8], name: &str) -> Result<&'static str, &'static str> {
        let mime = files::sniff(bytes, name);
        if let Some(m) = mime.filter(|m| m.starts_with("image/")) {
            return Ok(m);
        }
        if self != Self::Chat {
            return Err("Use a picture: PNG, JPEG, GIF or WebP.");
        }
        let mime = mime
            .filter(|m| !m.starts_with("text/"))
            .ok_or("Use a picture, a PDF or an office document.")?;
        if mime != "application/pdf" && has_macros(bytes) {
            return Err("Office files with macros are not taken.");
        }
        Ok(mime)
    }
}

/// Office files name their macro project: as it is in the new formats, two bytes a letter in the old ones.
fn has_macros(bytes: &[u8]) -> bool {
    let wide: Vec<u8> = b"_VBA_PROJECT".iter().flat_map(|b| [*b, 0]).collect();
    [b"vbaProject".as_slice(), wide.as_slice()]
        .iter()
        .any(|mark| bytes.windows(mark.len()).any(|w| w == *mark))
}

fn uploads(records: &Records) -> Collection<Document> {
    records.db.collection(UPLOADS)
}

fn parts(records: &Records) -> Collection<Document> {
    records.db.collection(PARTS)
}

pub async fn init(records: &Records) -> Result<(), String> {
    init_stored(
        records,
        UPLOADS,
        doc! { "orgId": 1, "who": 1 },
        PARTS,
        doc! { "upload": 1 },
    )
    .await
}

/// The indexes of a stored file and of its pieces: both go at their `expireAt`; each is also found by its own keys.
pub async fn init_stored(
    records: &Records,
    file: &str,
    file_keys: Document,
    piece: &str,
    piece_keys: Document,
) -> Result<(), String> {
    let gone = || {
        let at_once = IndexOptions::builder().expire_after(Duration::ZERO).build();
        IndexModel::builder()
            .keys(doc! { "expireAt": 1 })
            .options(at_once)
            .build()
    };
    let by = |keys: Document| IndexModel::builder().keys(keys).build();
    let made = async {
        records
            .db
            .collection::<Document>(file)
            .create_indexes([gone(), by(file_keys)])
            .await?;
        records
            .db
            .collection::<Document>(piece)
            .create_indexes([gone(), by(piece_keys)])
            .await
    };
    made.await
        .map(|_| ())
        .map_err(|e: mongodb::error::Error| e.to_string())
}

fn in_ms(ms: i64) -> DateTime {
    DateTime::from_millis(now_ms() + ms)
}

/// What the unused files of `filter` hold together.
async fn waiting(records: &Records, mut filter: Document) -> ApiResult<i64> {
    filter.insert("used", false);
    filter.insert("expireAt", doc! { "$gt": DateTime::now() });
    let sum = doc! { "$group": { "_id": Bson::Null, "bytes": { "$sum": "$size" } } };
    let mut rows = uploads(records)
        .aggregate([doc! { "$match": filter }, sum])
        .await?;
    Ok(if rows.advance().await? {
        rows.deserialize_current()?.get_i64("bytes").unwrap_or(0)
    } else {
        0
    })
}

#[derive(Deserialize)]
struct NewUpload {
    #[serde(rename = "for")]
    purpose: Purpose,
    name: String,
    size: i64,
}

async fn begin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<NewUpload>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let ip = client_ip(&headers);
    let s = help::allowed(&state, &headers, &org, "help-files", BEGIN).await?;
    state
        .limiter
        .check("help-files-day", ip.as_deref(), &org, A_DAY)?;
    if !input.purpose.offered(&s) {
        return Err(ApiError::not_found("Files are not taken here."));
    }
    if input.size < 1 {
        return Err(field_error("file", "This file is empty."));
    }
    if input.size > MAX_BYTES {
        let m = format!("Use a file of at most {MAX_MB} MB.");
        return Err(field_error("file", m));
    }
    let records = &state.records;
    let who = token_hash(&format!("{org}|{}", ip.unwrap_or_default()));
    room(records, &org, &who, input.size).await?;
    let key = seal::token(24);
    let row = doc! {
        "_id": token_hash(&key), "orgId": &org, "who": who, "for": input.purpose.id(), "state": "open", "used": false,
        "name": files::clean_name(&input.name), "size": input.size, "until": in_ms(VALID_MS), "expireAt": in_ms(COUNTS_MS),
    };
    uploads(records).insert_one(row).await?;
    let out = json!({ "upload": key, "partBytes": PART_BYTES });
    Ok((StatusCode::CREATED, Json(out)))
}

/// Refuses a file when what waits of this sender, or of everybody, would hold too much with it.
async fn room(records: &Records, org: &str, who: &str, size: i64) -> ApiResult<()> {
    let too_many = |m: &str| {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            format!("{m} Try again later."),
        )
    };
    if waiting(records, doc! { "orgId": org, "who": who }).await? + size > MINE_BYTES {
        return Err(too_many("You sent many files that are not used yet."));
    }
    if waiting(records, doc! { "orgId": org }).await? + size > ORG_BYTES {
        return Err(too_many("Too many files are being sent right now."));
    }
    Ok(())
}

/// Keeps a picture that a signed-in customer's phone sent whole, for the next ticket or reply they send. `whose` tells
/// one customer from another. The answer's `id` is its key for [`claim`], never the id of the file.
pub async fn keep_photo(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    settings: &Settings,
    whose: &str,
    name: &str,
    bytes: &[u8],
) -> ApiResult<Value> {
    let ip = client_ip(headers);
    for (scope, limit) in [("help-files", BEGIN), ("help-files-day", A_DAY)] {
        state.limiter.check(scope, ip.as_deref(), org, limit)?;
    }
    let purpose = Purpose::Problem;
    if !purpose.offered(settings) {
        return Err(ApiError::not_found("Files are not taken here."));
    }
    let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    if size > MAX_BYTES {
        let m = format!("Use a file of at most {MAX_MB} MB.");
        return Err(field_error("files", m));
    }
    let mime = purpose
        .judge(bytes, name)
        .map_err(|why| field_error("files", why))?;
    let records = &state.records;
    let who = token_hash(&format!("{org}|{whose}"));
    room(records, org, &who, size).await?;
    let name = files::clean_name(name);
    let meta = files::store(&records.db, org, help::VISITOR, &name, mime, bytes).await?;
    let key = seal::token(24);
    let row = doc! {
        "_id": token_hash(&key), "orgId": org, "who": who, "for": purpose.id(), "state": "kept", "used": false,
        "name": &name, "size": size, "file": &meta.id, "until": in_ms(VALID_MS), "expireAt": in_ms(COUNTS_MS),
    };
    uploads(records).insert_one(row).await?;
    Ok(json!({ "id": key, "name": name, "mime": mime, "size": size }))
}

fn over() -> ApiError {
    ApiError::not_found("This upload has ended. Add the file again.")
}

fn alive(org: &str, key: &str) -> Document {
    doc! { "_id": token_hash(key), "orgId": org, "until": { "$gt": DateTime::now() } }
}

/// One piece, counted from 0. Sending a piece again replaces it.
async fn part(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key, n)): Path<(String, String, i64)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    help::allowed(&state, &headers, &org, "help-file-parts", PIECES).await?;
    let records = &state.records;
    let mut open = alive(&org, &key);
    open.insert("state", "open");
    let row = uploads(records).find_one(open).await?.ok_or_else(over)?;
    // Never more than the size it was announced with: that is what the limits count.
    let size = row.get_i64("size").unwrap_or(0);
    let room = (size - n.clamp(0, MAX_BYTES) * PART_BYTES).clamp(0, PART_BYTES);
    if n < 0 || bytes.is_empty() || i64::try_from(bytes.len()).unwrap_or(i64::MAX) > room {
        return Err(refuse("This piece is not part of the file."));
    }
    let id = row.get_str("_id").unwrap_or_default();
    let data = Binary {
        subtype: BinarySubtype::Generic,
        bytes: bytes.to_vec(),
    };
    parts(records)
        .replace_one(
            doc! { "_id": format!("{id}:{n}") },
            doc! { "upload": id, "n": n, "data": data, "expireAt": in_ms(VALID_MS) },
        )
        .upsert(true)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn whole(records: &Records, id: &str) -> ApiResult<Vec<u8>> {
    let of_it = doc! { "upload": id };
    let mut rows = parts(records)
        .find(of_it.clone())
        .sort(doc! { "n": 1 })
        .await?;
    let mut bytes = Vec::new();
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        bytes.extend(d.get_binary_generic("data").ok().into_iter().flatten());
    }
    parts(records).delete_many(of_it).await?;
    Ok(bytes)
}

/// All pieces are sent: the file is put together, looked at and kept, once.
async fn done(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    help::allowed(&state, &headers, &org, "help-files-done", BEGIN).await?;
    let records = &state.records;
    let mut open = alive(&org, &key);
    open.insert("state", "open");
    let row = uploads(records)
        .find_one_and_update(open, doc! { "$set": { "state": "closing" } })
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(over)?;
    let id = row.get_str("_id").unwrap_or_default();
    let name = row.get_str("name").unwrap_or("file");
    let bytes = whole(records, id).await?;
    let complete = i64::try_from(bytes.len()).ok() == row.get_i64("size").ok();
    let judged = if complete {
        purpose_of(&row).judge(&bytes, name)
    } else {
        Err("The file did not arrive completely. Add it again.")
    };
    let mime = match judged {
        Ok(mime) => mime,
        Err(why) => {
            uploads(records).delete_one(doc! { "_id": id }).await?;
            return Err(field_error("file", why));
        }
    };
    let meta = files::store(&records.db, &org, help::VISITOR, name, mime, &bytes).await?;
    uploads(records)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "state": "kept", "file": &meta.id } },
        )
        .await?;
    Ok(Json(
        json!({ "upload": key, "name": meta.name, "mime": meta.mime, "size": meta.size }),
    ))
}

fn purpose_of(row: &Document) -> Purpose {
    match row.get_str("for") {
        Ok("chat") => Purpose::Chat,
        Ok("sos") => Purpose::Sos,
        _ => Purpose::Problem,
    }
}

/// The stored files behind the keys a form sends, as a record keeps them. A key of another organization, another form or
/// of nobody is refused, and so are more files than `most`.
pub async fn claim(
    records: &Records,
    org: &str,
    purpose: Purpose,
    keys: &[String],
    most: usize,
) -> ApiResult<Vec<Value>> {
    if keys.len() > most {
        let m = format!(
            "Add at most {most} file{}.",
            if most == 1 { "" } else { "s" }
        );
        return Err(field_error("files", m));
    }
    let mut found = Vec::new();
    for key in keys {
        let mut kept = alive(org, key);
        kept.extend(doc! { "for": purpose.id(), "state": "kept" });
        let row = uploads(records)
            .find_one_and_update(kept, doc! { "$set": { "used": true } })
            .await?;
        let file = row.and_then(|r| r.get_str("file").ok().map(str::to_owned));
        let file =
            file.ok_or_else(|| field_error("files", "A file is no longer there. Add it again."))?;
        found.push(json!({ "id": file }));
    }
    Ok(found)
}

/// What the help page needs to know about files.
pub fn told(s: &Settings) -> Value {
    json!({ "maxMb": MAX_MB, "screenshots": if s.problem.screenshots { s.problem.max_screenshots } else { 0 } })
}

pub fn public_router() -> Router<AppState> {
    let at = |step: &str| format!("/public/o/{{org}}/support/files{step}");
    Router::new()
        .route(&at(""), post(begin))
        .route(&at("/{upload}/done"), post(done))
        .route(&at("/{upload}/{n}"), post(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_what_its_bytes_say() {
        let png = b"\x89PNG\r\n\x1a\nxx".as_slice();
        for p in [Purpose::Problem, Purpose::Sos, Purpose::Chat] {
            assert_eq!(p.judge(png, "a.exe"), Ok("image/png"));
            for (name, bytes) in [
                ("a.png", b"MZ\x90\0".as_slice()),
                ("a.png", b"<svg onload=alert(1)>".as_slice()),
                ("a.html", b"<script>1</script>".as_slice()),
                ("a.txt", b"hello".as_slice()),
            ] {
                assert!(p.judge(bytes, name).is_err(), "{name}");
            }
        }
        let pdf = b"%PDF-1.7".as_slice();
        assert_eq!(Purpose::Chat.judge(pdf, "a.pdf"), Ok("application/pdf"));
        assert!(Purpose::Problem.judge(pdf, "a.pdf").is_err());
        let docx = b"PK\x03\x04[Content_Types].xml word/document.xml".as_slice();
        assert!(Purpose::Chat.judge(docx, "a.docx").is_ok());
        let macros = b"PK\x03\x04[Content_Types].xml word/vbaProject.bin".as_slice();
        assert!(Purpose::Chat.judge(macros, "a.docx").is_err());
        let mut old = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1 ".to_vec();
        assert!(Purpose::Chat.judge(&old, "a.doc").is_ok());
        old.extend(b"_VBA_PROJECT".iter().flat_map(|b| [*b, 0]));
        assert!(Purpose::Chat.judge(&old, "a.doc").is_err());
    }
}
