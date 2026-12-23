//! The media library: pictures and documents in folders, videos kept by their web address, where each one is used, and
//! bringing one in from a web address (`import`).
//!
//! A file says its folder as a path (`Brand/Logos`). The folders people make are kept beside the files, so an empty
//! one stays; a folder that only a file names is one too.

mod api;
pub mod drive;
#[cfg(test)]
mod drive_tests;
pub mod import;
#[cfg(test)]
pub mod tests;

pub use api::{router, tools};

use crate::common::{every, fields, live, picked, refuse, save};
use crate::store::{self, Kept, Row};
use crate::util::{list, text};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::files;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::{Actor, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const FOLDERS: &str = "_media_folders";
const MODULE: &str = "media";
const PAGE: usize = 48;
/// How deep folders go, how long a name is, and how many an organization keeps.
const DEPTH: usize = 5;
const NAME: usize = 60;
const MANY: i64 = 300;
/// At most this many files are moved or deleted at once.
const AT_ONCE: usize = 100;
const GONE: &str = "This folder is not here any more.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub path: String,
}

impl Kept for Folder {
    const COLL: &'static str = FOLDERS;
    const GONE: &'static str = GONE;
}

// ---- Paths ----

/// A path as it is kept: names without spaces around them, between single slashes.
fn tidy(path: &str) -> Result<String, &'static str> {
    let names: Vec<&str> = path
        .split('/')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    if names.len() > DEPTH {
        return Err("Folders go at most five deep");
    }
    if names.iter().any(|n| n.chars().count() > NAME) {
        return Err("Keep the name of a folder under 60 characters");
    }
    Ok(names.join("/"))
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

fn inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Where `path` is once the folder `from` is `to` ("" is the top); `None` when it is not inside.
fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    if !inside(path, from) {
        return None;
    }
    let rest = path[from.len()..].trim_start_matches('/');
    let parts = [to, rest].into_iter().filter(|p| !p.is_empty());
    Some(parts.collect::<Vec<_>>().join("/"))
}

fn folder_of(r: &RecordView) -> String {
    tidy(&text(&r.values, "folder").unwrap_or_default()).unwrap_or_default()
}

/// Every folder with the number of files right in it.
async fn folders(
    records: &Records,
    org: &str,
    files: &[RecordView],
) -> ApiResult<BTreeMap<String, usize>> {
    let mut all = BTreeMap::new();
    let mut add = |path: &str, files: usize| {
        *all.entry(path.to_owned()).or_insert(0) += files;
        let mut p = parent(path);
        while !p.is_empty() {
            all.entry(p.to_owned()).or_insert(0);
            p = parent(p);
        }
    };
    for f in store::find::<Folder>(records, org, doc! {}).await? {
        add(&f.data.path, 0);
    }
    for f in files {
        let path = folder_of(f);
        if !path.is_empty() {
            add(&path, 1);
        }
    }
    Ok(all)
}

/// What every way of saving a file in the library keeps to.
pub fn check_write(d: &mut Draft) -> ApiResult<()> {
    if d.module != MODULE || !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let mut problems = Vec::new();
    match tidy(d.text("folder")) {
        Ok(path) => {
            let path = Some(path).filter(|p| !p.is_empty());
            d.values.insert("folder".into(), json!(path));
        }
        Err(why) => problems.push(("folder", why)),
    }
    if d.text("kind") == "video" {
        if !d.text("address").trim().starts_with("https://") {
            problems.push((
                "address",
                "Give the video's address, starting with https://",
            ));
        }
    } else if !d.values.get("file").is_some_and(Value::is_object) {
        problems.push(("file", "Pick a file"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(fields(&problems))
    }
}

// ---- Where a file is used ----

/// Modules that use files: the field that names the record, and the fields that point at a file, by its id or by its
/// public address.
const USES: [(&str, &str, &[&str]); 5] = [
    ("banners", "name", &["background", "photo", "logo"]),
    ("posts", "title", &["mediaUrl", "mediaUrls"]),
    ("campaigns", "name", &["mediaUrl", "body"]),
    ("links", "label", &["previewImage"]),
    ("approvals", "title", &["banner"]),
];

/// What points at each of these records of `place` (`media` or `banners`).
pub async fn usage(
    records: &Records,
    org: &str,
    place: &str,
    ids: &[String],
) -> ApiResult<HashMap<String, Vec<Value>>> {
    let mut out: HashMap<String, Vec<Value>> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    // Ids are the engine's own (letters and digits), so they need no escaping.
    let any = ids.join("|");
    let points = format!("^({any})$|/{place}/({any})/");
    for (module, title, keys) in USES {
        let some: Vec<Document> = keys
            .iter()
            .map(|k| doc! { format!("values.{k}"): { "$regex": &points } })
            .collect();
        let found: Vec<Document> = records
            .coll(module)
            .find(doc! { "orgId": org, "deletedAt": Bson::Null, "$or": some })
            .await?
            .try_collect()
            .await?;
        for r in found.iter().map(RecordView::from_doc) {
            let said: Vec<String> = keys.iter().filter_map(|k| text(&r.values, k)).collect();
            for id in ids {
                let address = format!("/{place}/{id}/");
                if said.iter().any(|x| x == id || x.contains(&address)) {
                    out.entry(id.clone()).or_default().push(json!({
                        "module": module, "id": r.id, "title": text(&r.values, title), "status": text(&r.values, "status"),
                    }));
                }
            }
        }
    }
    Ok(out)
}

// ---- What people see ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Ask {
    /// A folder's path like `Brand/Logos`; empty for the top.
    pub folder: String,
    /// Look in every folder.
    pub everywhere: bool,
    /// logo, background, photo, sticker, document or video.
    pub kind: String,
    pub tag: String,
    /// Part of a name, description or tag.
    pub q: String,
    pub page: Option<usize>,
}

impl Ask {
    fn takes(&self, r: &RecordView, folder: &str) -> bool {
        let tags = list(&r.values, "tags");
        let q = self.q.trim().to_lowercase();
        let words = ["name", "altText"].map(|k| text(&r.values, k).unwrap_or_default());
        let says = |w: &String| w.to_lowercase().contains(&q);
        (self.everywhere || folder_of(r) == folder)
            && (self.kind.is_empty() || text(&r.values, "kind").as_ref() == Some(&self.kind))
            && (self.tag.is_empty() || tags.contains(&self.tag))
            && (q.is_empty() || words.iter().chain(&tags).any(says))
    }
}

pub async fn library(records: &Records, org: &str, a: &Ask) -> ApiResult<Value> {
    let all = every(records, org, MODULE).await?;
    let folder = tidy(&a.folder).map_err(refuse)?;
    let tree = folders(records, org, &all).await?;
    if !folder.is_empty() && !tree.contains_key(&folder) {
        return Err(ApiError::not_found(GONE));
    }
    let tags: BTreeSet<String> = all.iter().flat_map(|r| list(&r.values, "tags")).collect();
    let mut found: Vec<&RecordView> = all.iter().filter(|r| a.takes(r, &folder)).collect();
    found.sort_by(|x, y| y.created_at.cmp(&x.created_at).then(x.id.cmp(&y.id)));
    let page = a.page.unwrap_or(1).max(1);
    let shown = found
        .iter()
        .skip((page - 1).saturating_mul(PAGE))
        .take(PAGE);
    let shown: Vec<&RecordView> = shown.copied().collect();
    let ids: Vec<String> = shown.iter().map(|r| r.id.clone()).collect();
    let used = usage(records, org, MODULE, &ids).await?;
    let files: Vec<Value> = shown
        .iter()
        .map(|r| {
            let mut v = r.json();
            v["used"] = json!(used.get(&r.id).map_or(0, Vec::len));
            v
        })
        .collect();
    let rows: Vec<Value> = tree
        .iter()
        .map(|(path, files)| {
            let name = path.rsplit('/').next().unwrap_or_default();
            json!({ "path": path, "name": name, "parent": parent(path), "files": files })
        })
        .collect();
    let top = all.iter().filter(|r| folder_of(r).is_empty()).count();
    Ok(json!({
        "folder": folder, "folders": rows, "top": top, "all": all.len(), "files": files, "total": found.len(),
        "page": page, "pageSize": PAGE, "tags": tags,
    }))
}

/// One file with its size in pixels and everything that uses it.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = live(records, org, MODULE, id).await?;
    let size = match r.values.get("file").and_then(|f| f["id"].as_str()) {
        Some(f) => files::bytes(&records.db, org, f)
            .await?
            .and_then(|(_, b)| files::dimensions(&b)),
        None => None,
    };
    let ids = [id.to_owned()];
    let used = usage(records, org, MODULE, &ids).await?.remove(id);
    Ok(json!({
        "file": r.json(), "width": size.map(|s| s.0), "height": size.map(|s| s.1), "usedIn": used.unwrap_or_default(),
    }))
}

// ---- Folders ----

fn named(path: &str) -> ApiResult<String> {
    let path = tidy(path).map_err(|why| fields(&[("path", why)]))?;
    if path.is_empty() {
        return Err(fields(&[("path", "Give the folder a name")]));
    }
    Ok(path)
}

/// Is there no folder of that name yet, also not one that only differs in capitals? `but` is the one being renamed.
fn free(tree: &BTreeMap<String, usize>, path: &str, but: &str) -> ApiResult<()> {
    let same = path.to_lowercase();
    if tree.keys().any(|p| p.to_lowercase() == same && p != but) {
        return Err(fields(&[(
            "path",
            "There is a folder of that name already",
        )]));
    }
    Ok(())
}

async fn keep(
    records: &Records,
    org: &str,
    path: &str,
    by: &str,
) -> ApiResult<Option<Row<Folder>>> {
    let data = Folder {
        path: path.to_owned(),
    };
    store::once(records, org, &format!("folder:{path}"), data, by).await
}

pub async fn make(records: &Records, org: &str, path: &str, by: &str) -> ApiResult<Value> {
    let path = named(path)?;
    let all = every(records, org, MODULE).await?;
    free(&folders(records, org, &all).await?, &path, "")?;
    if store::count::<Folder>(records, org, doc! {}).await? >= MANY {
        return Err(refuse("An organization keeps at most 300 folders."));
    }
    keep(records, org, &path, by).await?;
    Ok(json!({ "path": path }))
}

/// Puts a folder with everything in it somewhere else or under another name.
pub async fn shift(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
    by: &str,
) -> ApiResult<Value> {
    let (from, to) = (tidy(from).map_err(refuse)?, named(to)?);
    let all = every(records, org, MODULE).await?;
    let tree = folders(records, org, &all).await?;
    if from.is_empty() || !tree.contains_key(&from) {
        return Err(ApiError::not_found(GONE));
    }
    if from == to {
        return Ok(json!({ "path": to, "files": 0 }));
    }
    if inside(&to, &from) {
        return Err(fields(&[("path", "A folder cannot go into itself")]));
    }
    free(&tree, &to, &from)?;
    for p in tree.keys().filter_map(|p| moved(p, &from, &to)) {
        tidy(&p).map_err(|why| fields(&[("path", why)]))?;
    }
    let files = remap(records, org, &all, &from, &to, by).await?;
    Ok(json!({ "path": to, "files": files }))
}

/// Takes a folder away. Its files and folders go one level up; no file is deleted.
pub async fn drop_folder(records: &Records, org: &str, path: &str, by: &str) -> ApiResult<Value> {
    let path = tidy(path).map_err(refuse)?;
    let all = every(records, org, MODULE).await?;
    if path.is_empty() || !folders(records, org, &all).await?.contains_key(&path) {
        return Err(ApiError::not_found(GONE));
    }
    let up = parent(&path).to_owned();
    let files = remap(records, org, &all, &path, &up, by).await?;
    Ok(json!({ "path": up, "files": files }))
}

async fn remap(
    records: &Records,
    org: &str,
    all: &[RecordView],
    from: &str,
    to: &str,
    by: &str,
) -> ApiResult<usize> {
    // The new folder first, so that it is there also when no file is in it.
    if !to.is_empty() {
        keep(records, org, to, by).await?;
    }
    let mut n = 0;
    for r in all {
        if let Some(path) = moved(&folder_of(r), from, to) {
            put_in(records, org, r, &path, by).await?;
            n += 1;
        }
    }
    for f in store::find::<Folder>(records, org, doc! {}).await? {
        if let Some(path) = moved(&f.data.path, from, to) {
            if !path.is_empty() {
                keep(records, org, &path, by).await?;
            }
            store::remove(records, org, FOLDERS, doc! { "_id": &f.id }).await?;
        }
    }
    Ok(n)
}

async fn put_in(
    records: &Records,
    org: &str,
    r: &RecordView,
    path: &str,
    by: &str,
) -> ApiResult<()> {
    let path = Some(path).filter(|p| !p.is_empty());
    let set = Map::from_iter([("folder".to_owned(), json!(path))]);
    save(records, org, MODULE, r, set, by).await?;
    Ok(())
}

// ---- Several files at once ----

pub async fn put_files(
    records: &Records,
    org: &str,
    ids: &[String],
    folder: &str,
    by: &str,
) -> ApiResult<Value> {
    let folder = tidy(folder).map_err(|why| fields(&[("folder", why)]))?;
    let files = picked(records, org, MODULE, ids, AT_ONCE).await?;
    if !folder.is_empty() {
        let all = every(records, org, MODULE).await?;
        if !folders(records, org, &all).await?.contains_key(&folder) {
            return Err(fields(&[("folder", GONE)]));
        }
    }
    for r in &files {
        put_in(records, org, r, &folder, by).await?;
    }
    Ok(json!({ "moved": files.len() }))
}

/// Puts files in the bin, where a record can be restored.
pub async fn bin(records: &Records, org: &str, ids: &[String], by: &str) -> ApiResult<Value> {
    let files = picked(records, org, MODULE, ids, AT_ONCE).await?;
    for r in &files {
        records
            .set_deleted(org, MODULE, &r.id, true, None, &Actor::person(by))
            .await?;
    }
    Ok(json!({ "deleted": files.len() }))
}
