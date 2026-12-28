//! Bringing a file in: a session says what is coming (`start`), its bytes arrive in parts of [`store::PART`] bytes in
//! any order and may be sent again (`part`), and `finish` looks at what arrived, holds it to the rules and puts it in
//! the library. The browser, upload links, imports and MCP all come through here, so one set of rules covers them.
//! A session nobody finishes is forgotten after a day, with its bytes.

use crate::folders::Tree;
use crate::library::{self, Stored};
use crate::model::{self, FileRow, LIBRARY, Viewer, kind_of};
use crate::rules;
use crate::share;
use crate::store::{self, Entry, PART};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::{clean_name, dimensions};
use portal_engine::records::Records;
use portal_engine::seal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SESSIONS: &str = "upload_sessions";
const STALE_MS: i64 = 24 * 3_600_000;
/// Unfinished uploads one person (or one upload link) may have at a time.
const MAX_OPEN: u64 = 200;

/// An upload on its way.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// Also the name its bytes are stored under.
    #[serde(rename = "_id")]
    pub id: String,
    pub org: String,
    pub by: String,
    pub name: String,
    pub size: i64,
    pub folder: Option<String>,
    pub visibility: String,
    /// The file it gets new bytes for, instead of becoming a new one.
    pub replace: Option<String>,
    /// `upload`, `import`, `link` or `edit`.
    pub source: String,
    /// Where an import came from.
    pub from: Option<String>,
    /// Whose rules it is held to.
    pub surface: String,
    /// The upload link it came through, who sent it, and the hash of the key that person's browser holds.
    pub link: Option<String>,
    pub sender: Option<String>,
    pub key_hash: Option<String>,
    /// `open`, `busy` (being finished) or `done`.
    pub status: String,
    /// The file it became.
    pub file: Option<String>,
    pub created_at: DateTime,
}

/// What is coming.
#[derive(Debug, Clone, Default)]
pub struct NewUpload {
    pub name: String,
    pub size: i64,
    pub folder: Option<String>,
    pub visibility: Option<String>,
    pub replace: Option<String>,
    pub source: &'static str,
    pub from: Option<String>,
}

impl Session {
    pub fn new(org: &str, by: &str, new: NewUpload) -> Self {
        Self {
            id: store::new_id(),
            org: org.into(),
            by: by.into(),
            name: clean_name(&new.name),
            size: new.size,
            folder: new.folder,
            visibility: new.visibility.unwrap_or_else(|| "team".into()),
            replace: new.replace,
            source: new.source.into(),
            from: new.from,
            surface: "portals".into(),
            link: None,
            sender: None,
            key_hash: None,
            status: "open".into(),
            file: None,
            created_at: DateTime::now(),
        }
    }

    fn parts(&self) -> i64 {
        let part = part_len();
        (self.size + part - 1) / part
    }

    /// How the browser sends it.
    pub fn view(&self) -> Value {
        json!({ "id": self.id, "partSize": PART, "parts": self.parts() })
    }
}

fn part_len() -> i64 {
    i64::try_from(PART).unwrap_or(i64::MAX)
}

pub fn sessions(records: &Records) -> Collection<Session> {
    records.db.collection(SESSIONS)
}

/// The bytes of every upload that is not finished yet.
async fn on_the_way(records: &Records, org: &str) -> ApiResult<i64> {
    let rows: Vec<Document> = sessions(records)
        .aggregate([
            doc! { "$match": { "org": org, "status": { "$ne": "done" } } },
            doc! { "$group": { "_id": null, "bytes": { "$sum": "$size" } } },
        ])
        .with_type::<Document>()
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .first()
        .and_then(|d| d.get_i64("bytes").ok())
        .unwrap_or(0))
}

/// Saves a session that was checked by its maker. Everything on its way counts as if it had arrived, this one too, so
/// many uploads at once cannot fill more than there is.
pub async fn open(records: &Records, s: &Session) -> ApiResult<()> {
    let mine = doc! { "org": &s.org, "by": &s.by, "link": &s.link, "status": { "$ne": "done" } };
    if sessions(records).count_documents(mine).await? >= MAX_OPEN {
        return Err(ApiError::bad_request(
            "Too many uploads are still running. Wait for some to finish.",
        ));
    }
    sessions(records).insert_one(s).await?;
    let room = rules::room(records, &s.org, on_the_way(records, &s.org).await?).await;
    if room.is_err() {
        sessions(records).delete_one(doc! { "_id": &s.id }).await?;
    }
    room
}

/// Starts an upload of a signed-in person.
pub async fn start(
    records: &Records,
    org: &str,
    new: NewUpload,
    who: &Viewer,
) -> ApiResult<Session> {
    let mut s = Session::new(org, &who.email, new);
    library::visible_as(&s.visibility)?;
    if s.size < 1 {
        return Err(ApiError::bad_request("This file is empty."));
    }
    if let Some(id) = &s.replace {
        library::live(records, org, id, who).await?;
    } else {
        let tree = Tree::load(records, org).await?;
        s.folder = tree.target(s.folder.as_deref())?;
    }
    rules::load(records, org, &s.surface)
        .await?
        .check_promise(&s.name, s.size)
        .map_err(ApiError::bad_request)?;
    open(records, &s).await?;
    Ok(s)
}

fn gone() -> ApiError {
    ApiError::not_found("This upload does not exist any more. Start it again.")
}

/// The session, for the person who started it.
pub async fn mine(records: &Records, org: &str, id: &str, who: &Viewer) -> ApiResult<Session> {
    sessions(records)
        .find_one(doc! { "_id": id, "org": org, "by": &who.email, "link": Bson::Null })
        .await?
        .ok_or_else(gone)
}

/// The session of someone outside, by the key their browser got when it started.
pub async fn outside(records: &Records, id: &str, key: &str) -> ApiResult<Session> {
    sessions(records)
        .find_one(doc! { "_id": id, "keyHash": portal_engine::links::token_hash(key) })
        .await?
        .ok_or_else(gone)
}

/// Takes part `n` (from 0). Sending a part again is fine.
pub async fn part(records: &Records, s: &Session, n: i64, bytes: &[u8]) -> ApiResult<()> {
    if s.status != "open" {
        return Err(gone());
    }
    if !(0..s.parts()).contains(&n) {
        return Err(ApiError::bad_request("This file has no such part."));
    }
    let want = (s.size - n * part_len()).min(part_len());
    if i64::try_from(bytes.len()) != Ok(want) {
        return Err(ApiError::bad_request(format!(
            "Part {n} must be {want} bytes, not {}.",
            bytes.len()
        )));
    }
    store::put_part(&records.db, &s.id, n, bytes).await
}

/// How far an upload is: the parts that are still missing. One that stopped halfway goes on from there.
pub async fn progress(records: &Records, s: &Session) -> ApiResult<Value> {
    let mut v = s.view();
    let missing: Vec<i64> = if s.status == "open" {
        let here = store::part_numbers(&records.db, &s.id).await?;
        (0..s.parts()).filter(|n| !here.contains(n)).collect()
    } else {
        Vec::new()
    };
    v["missing"] = json!(missing);
    Ok(v)
}

/// Stops an upload. One that is being finished right now is left to finish.
pub async fn cancel(records: &Records, s: &Session) -> ApiResult<()> {
    forget(records, s, doc! { "$in": ["open"] }).await
}

/// Forgets an upload in this state and its bytes; an upload link gets its place back.
async fn forget(records: &Records, s: &Session, status: Document) -> ApiResult<()> {
    let res = sessions(records)
        .delete_one(doc! { "_id": &s.id, "status": status })
        .await?;
    if res.deleted_count > 0 {
        store::drop_blobs(&records.db, std::slice::from_ref(&s.id)).await?;
        if let Some(link) = &s.link {
            share::give_back(records, link).await?;
        }
    }
    Ok(())
}

/// What arrived: its type from its bytes, and a picture's width and height.
async fn look(records: &Records, s: &Session) -> ApiResult<(&'static str, Option<(u32, u32)>)> {
    let db = &records.db;
    let head_len = if model::needs_whole(&s.name) {
        s.size
    } else {
        s.size.min(4 * part_len())
    };
    let head = store::read_all(db, &s.id, 0, head_len - 1).await?;
    let tail = if head_len < s.size {
        store::read_all(db, &s.id, (s.size - part_len()).max(head_len), s.size - 1).await?
    } else {
        Vec::new()
    };
    let mime = model::sniff(&head, &tail, &s.name).ok_or_else(|| {
        ApiError::bad_request(if model::promised(&s.name).is_some() {
            "This file is damaged, or it is not what its name says."
        } else {
            "The library does not take this type of file."
        })
    })?;
    Ok((mime, dimensions(&head)))
}

/// Checks what arrived and puts it in the library.
async fn keep(records: &Records, s: &Session, who: &Viewer) -> ApiResult<FileRow> {
    // Something failed right after these bytes were kept: they are in the library already.
    let kept = doc! { "org": &s.org, "blob": &s.id };
    if let Some(f) = store::files(&records.db).find_one(kept).await? {
        return Ok(f);
    }
    let arrived = store::parts_stored(&records.db, &s.id).await?;
    if i64::try_from(arrived) != Ok(s.parts()) {
        return Err(ApiError::bad_request(format!(
            "Only {arrived} of {} parts arrived. Send the missing ones and finish again.",
            s.parts()
        )));
    }
    let (mime, sides) = look(records, s).await?;
    rules::load(records, &s.org, &s.surface)
        .await?
        .check(mime, s.size, sides)
        .map_err(ApiError::bad_request)?;
    if let Some(link) = &s.link {
        share::check_kind(records, link, kind_of(mime), s.size).await?;
    }
    rules::room(records, &s.org, s.size).await?;
    let bytes = Stored {
        blob: s.id.clone(),
        mime: mime.into(),
        size: s.size,
        sides: sides.map(|(w, h)| (i64::from(w), i64::from(h))),
        sha256: store::fingerprint(&records.db, &s.id, s.size).await?,
        by: s.by.clone(),
    };
    if let Some(id) = &s.replace {
        let f = library::live(records, &s.org, id, who).await?;
        let action = if s.source == "edit" {
            "edited"
        } else {
            "replaced"
        };
        return library::replace(records, &f, &bytes, action).await;
    }
    let f = row(s, bytes);
    store::files(&records.db).insert_one(&f).await?;
    let action = match s.source.as_str() {
        "import" => "imported",
        "link" => "received",
        _ => "uploaded",
    };
    let mut e = Entry::new(action, &s.by);
    if let Some(text) = s.from.as_ref().or(s.sender.as_ref()) {
        e = e.detail(text.as_str());
    }
    store::note(&records.db, &s.org, &f.id, e).await?;
    store::tell(records, "created", &f, &s.by, &[], None).await;
    Ok(f)
}

fn row(s: &Session, b: Stored) -> FileRow {
    let now = DateTime::now();
    let (width, height) = b.sides.unzip();
    // A name that does not say what the file is gets the extension of its type.
    let name = match (model::promised(&s.name), model::format_of(&b.mime)) {
        (None, Some(ext)) => format!("{}.{ext}", s.name),
        _ => s.name.clone(),
    };
    FileRow {
        id: store::new_id(),
        org: s.org.clone(),
        portal: LIBRARY.into(),
        name_key: name.to_lowercase(),
        name,
        kind: kind_of(&b.mime).into(),
        mime: b.mime,
        size: b.size,
        width,
        height,
        sha256: Some(b.sha256),
        blob: Some(b.blob),
        version: 1,
        versions: Vec::new(),
        bytes_at: now,
        bytes_by: b.by,
        rev: 1,
        folder: s.folder.clone(),
        public_key: (s.visibility == "public").then(|| seal::token(24)),
        public_until: (s.visibility == "public")
            .then(|| library::public_until(None))
            .and_then(Result::ok),
        public_opens: 0,
        visibility: s.visibility.clone(),
        note: None,
        owner: s.by.clone(),
        sender: s.sender.clone(),
        source: s.source.clone(),
        link: s.link.clone(),
        module: None,
        field: None,
        record: None,
        url: None,
        created_at: now,
        updated_at: now,
        told_at: None,
        deleted_at: None,
        deleted_by: None,
        delete_reason: None,
        downloads: 0,
        drive: None,
    }
}

/// Finishes an upload: the file it became. A file the rules refuse is forgotten with its bytes; when only parts are
/// missing the upload stays open. Finishing twice answers the same file.
pub async fn finish(records: &Records, s: &Session, who: &Viewer) -> ApiResult<FileRow> {
    let claimed = sessions(records)
        .update_one(
            doc! { "_id": &s.id, "status": "open" },
            doc! { "$set": { "status": "busy" } },
        )
        .await?;
    if claimed.matched_count == 0 {
        let now = sessions(records).find_one(doc! { "_id": &s.id }).await?;
        return match now.and_then(|n| n.file) {
            Some(id) => library::find(records, &s.org, &id, who).await,
            None => Err(ApiError::new(
                StatusCode::CONFLICT,
                "This upload is being finished. Wait a moment.",
            )),
        };
    }
    let arrived = store::parts_stored(&records.db, &s.id).await?;
    match keep(records, s, who).await {
        Ok(f) => {
            let done = doc! { "$set": { "status": "done", "file": &f.id } };
            sessions(records)
                .update_one(doc! { "_id": &s.id }, done)
                .await?;
            if let Some(link) = &s.link {
                share::received(records, link, f.size).await?;
            }
            Ok(f)
        }
        Err(e)
            if e.status.is_client_error()
                && i64::try_from(arrived).is_ok_and(|n| n == s.parts()) =>
        {
            forget(records, s, doc! { "$ne": "done" }).await?;
            Err(e)
        }
        // Parts are missing, or something failed here: it can be finished again.
        Err(e) => {
            sessions(records)
                .update_one(doc! { "_id": &s.id }, doc! { "$set": { "status": "open" } })
                .await?;
            Err(e)
        }
    }
}

/// The file an upload became, as its sender gets it: with the other file that holds the same bytes, if there is one.
pub async fn answer(records: &Records, f: &FileRow, who: &Viewer) -> ApiResult<Value> {
    let same = store::files(&records.db)
        .find_one(doc! {
            "org": &f.org, "sha256": &f.sha256, "_id": { "$ne": &f.id }, "deletedAt": Bson::Null, "$and": [who.filter()],
        })
        .await?;
    let tree = Tree::load(records, &f.org).await?;
    let mut v = library::shown(f, &tree, who);
    v["sameAs"] = json!(same.map(|s| json!({ "id": s.id, "name": s.name })));
    Ok(v)
}

/// A whole file that is already in memory (MCP), through the same checks.
pub async fn whole(
    records: &Records,
    org: &str,
    mut new: NewUpload,
    bytes: &[u8],
    who: &Viewer,
) -> ApiResult<FileRow> {
    new.size = i64::try_from(bytes.len()).map_err(|e| ApiError::internal(&e))?;
    let s = start(records, org, new, who).await?;
    for (n, p) in (0_i64..).zip(bytes.chunks(PART)) {
        part(records, &s, n, p).await?;
    }
    finish(records, &s, who).await
}

/// Forgets uploads nobody finished within a day, and the notes of finished ones.
pub async fn sweep(records: &Records) -> ApiResult<u64> {
    let before = DateTime::from_millis(DateTime::now().timestamp_millis() - STALE_MS);
    let old: Vec<Session> = sessions(records)
        .find(doc! { "createdAt": { "$lt": before } })
        .limit(1000)
        .await?
        .try_collect()
        .await?;
    for s in &old {
        // A server that stopped while finishing may have kept the file already: its bytes stay.
        let kept = store::files(&records.db)
            .find_one(doc! { "$or": [{ "blob": &s.id }, { "versions.blob": &s.id }] })
            .await?
            .is_some();
        if s.status != "done" && !kept {
            forget(records, s, doc! { "$ne": "done" }).await?;
        }
        sessions(records).delete_one(doc! { "_id": &s.id }).await?;
    }
    Ok(old.len() as u64)
}
