//! The media organizer: files the library's loose files into folders by a rule (by kind, by month, by kind and month,
//! or by who uploaded them). A run is planned first (a preview that moves nothing), then applied, and an applied run
//! can be rolled back: every file goes to the folder it came from and the folders the run made are removed when they
//! are empty again. Owners and admins only.

use crate::folders::{self, Tree, field};
use crate::library::{self, Change};
use crate::model::{FileRow, LIBRARY, Viewer, iso};
use crate::store;
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const RUNS: &str = "organizer_runs";
pub const MOVES: &str = "organizer_moves";
/// What one run may plan: bigger libraries are done in several runs.
const MAX_FILES: i64 = 1000;
const NAME_MAX: usize = 80;
const RULES: &[(&str, &str)] = &[
    (
        "kind",
        "By kind: Images, Videos, Audio, Documents, Archives",
    ),
    ("month", "By month of upload: 2026-12"),
    ("kind-month", "By kind, then month: Images / 2026-12"),
    ("person", "By the person who uploaded them"),
];

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Start {
    /// `kind`, `month`, `kind-month` or `person`.
    pub rule: String,
    /// `unfiled` (default): only files in no folder. `all`: every file of the library.
    #[serde(default)]
    pub scope: Option<String>,
    /// True (default): only plan, move nothing.
    #[serde(default = "yes")]
    pub dry_run: bool,
}

fn yes() -> bool {
    true
}

fn busy(why: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, why)
}

/// A folder's name from a piece of text.
fn clean(text: &str) -> String {
    let name: String = text
        .chars()
        .map(|c| {
            if c.is_control() || c == '/' || c == '\\' {
                '_'
            } else {
                c
            }
        })
        .take(NAME_MAX)
        .collect();
    name.trim().to_owned()
}

fn kind_folder(kind: &str) -> &'static str {
    match kind {
        "image" => "Images",
        "video" => "Videos",
        "audio" => "Audio",
        "document" => "Documents",
        _ => "Archives",
    }
}

/// The folders a file goes into, from the top down.
fn plan_for(rule: &str, f: &FileRow) -> Vec<String> {
    let month = f
        .created_at
        .try_to_rfc3339_string()
        .map(|t| t.chars().take(7).collect::<String>())
        .unwrap_or_default();
    match rule {
        "kind" => vec![kind_folder(&f.kind).into()],
        "month" => vec![month],
        "kind-month" => vec![kind_folder(&f.kind).into(), month],
        _ => vec![clean(&f.owner)],
    }
}

fn text_path(parts: &[String]) -> String {
    parts.join(" / ")
}

/// The folder of this name inside `parent`, made when it is not there. Folders made now are noted in `made`.
async fn ensure(
    records: &Records,
    org: &str,
    path: &[String],
    by: &str,
    made: &mut Vec<String>,
) -> ApiResult<String> {
    let mut at: Option<String> = None;
    for name in path {
        let tree = Tree::load(records, org).await?;
        let found = tree
            .all()
            .iter()
            .find(|f| f.parent == at && f.name.to_lowercase() == name.to_lowercase())
            .map(|f| f.id.clone());
        at = Some(match found {
            Some(id) => id,
            None => {
                let id = folders::create(records, org, name, at.as_deref(), by)
                    .await?
                    .id;
                made.push(id.clone());
                id
            }
        });
    }
    at.ok_or_else(|| ApiError::bad_request("There is no folder to put the file in."))
}

pub fn rules() -> Value {
    json!(
        RULES
            .iter()
            .map(|(k, l)| json!({ "key": k, "label": l }))
            .collect::<Vec<_>>()
    )
}

/// Plans a run, and applies it at once unless it is a preview.
pub async fn start(records: &Records, org: &str, input: &Start, who: &Viewer) -> ApiResult<Value> {
    if !RULES.iter().any(|(k, _)| *k == input.rule) {
        return Err(field("rule", "Choose one of the ways to organize."));
    }
    let scope = input.scope.as_deref().unwrap_or("unfiled");
    if !["unfiled", "all"].contains(&scope) {
        return Err(field("scope", "Choose unfiled files or all files."));
    }
    let mut filter = doc! { "org": org, "portal": LIBRARY, "deletedAt": Bson::Null };
    if scope == "unfiled" {
        filter.insert("folder", Bson::Null);
    }
    let files: Vec<FileRow> = store::files(&records.db)
        .find(filter)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .limit(MAX_FILES)
        .await?
        .try_collect()
        .await?;
    let tree = Tree::load(records, org).await?;
    let run = store::new_id();
    let mut moves: Vec<Document> = Vec::new();
    for f in &files {
        let to = text_path(&plan_for(&input.rule, f));
        let here = tree.path_text(f.folder.as_deref());
        let (status, error) = if here.as_deref() == Some(to.as_str()) {
            ("in-place", Bson::Null)
        } else {
            ("pending", Bson::Null)
        };
        moves.push(doc! {
            "_id": store::new_id(), "org": org, "run": &run, "file": &f.id, "name": &f.name,
            "from": &f.folder, "fromPath": here, "to": to, "status": status, "error": error,
        });
    }
    if moves.iter().all(|m| m.get_str("status") != Ok("pending")) {
        return Err(ApiError::bad_request(if files.is_empty() {
            "There are no files to organize."
        } else {
            "Every file is already where this rule puts it."
        }));
    }
    let now = DateTime::now();
    store::coll(&records.db, RUNS)
        .insert_one(doc! {
            "_id": &run, "org": org, "by": &who.email, "rule": &input.rule, "scope": scope,
            "dryRun": input.dry_run, "status": "planned", "startedAt": now, "created": Vec::<String>::new(),
        })
        .await?;
    store::coll(&records.db, MOVES).insert_many(moves).await?;
    if input.dry_run {
        return detail(records, org, &run, 1, 25, None).await;
    }
    apply(records, org, &run, who).await
}

async fn run_doc(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    store::coll(&records.db, RUNS)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("This run does not exist."))
}

async fn set_status(records: &Records, org: &str, id: &str, set: Document) -> ApiResult<()> {
    store::coll(&records.db, RUNS)
        .update_one(doc! { "_id": id, "org": org }, doc! { "$set": set })
        .await?;
    Ok(())
}

async fn mark(records: &Records, id: &str, status: &str, error: Option<&str>) -> ApiResult<()> {
    store::coll(&records.db, MOVES)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "status": status, "error": error, "at": DateTime::now() } },
        )
        .await?;
    Ok(())
}

async fn moves_of(
    records: &Records,
    org: &str,
    run: &str,
    status: &str,
) -> ApiResult<Vec<Document>> {
    Ok(store::coll(&records.db, MOVES)
        .find(doc! { "org": org, "run": run, "status": status })
        .sort(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?)
}

/// Moves what the preview planned. A file that was moved or put in the trash since is left alone.
pub async fn apply(records: &Records, org: &str, id: &str, who: &Viewer) -> ApiResult<Value> {
    let run = run_doc(records, org, id).await?;
    if run.get_str("status") != Ok("planned") {
        return Err(busy("This run was already applied."));
    }
    let mut made: Vec<String> = Vec::new();
    for m in moves_of(records, org, id, "pending").await? {
        let (mid, file) = (
            m.get_str("_id").unwrap_or_default(),
            m.get_str("file").unwrap_or_default(),
        );
        let from = m.get_str("from").ok();
        let outcome = async {
            let f = library::live(records, org, file, who).await?;
            if f.folder.as_deref() != from {
                return Err(ApiError::bad_request(
                    "The file was moved since the preview.",
                ));
            }
            let path: Vec<String> = m
                .get_str("to")
                .unwrap_or_default()
                .split(" / ")
                .map(str::to_owned)
                .collect();
            let folder = ensure(records, org, &path, &who.email, &mut made).await?;
            let change = Change {
                folder: Some(Some(folder)),
                reason: Some(format!("Media organizer run {id}")),
                ..Change::default()
            };
            library::change(records, org, file, &change, who).await?;
            Ok::<(), ApiError>(())
        }
        .await;
        match outcome {
            Ok(()) => mark(records, mid, "done", None).await?,
            Err(e) if e.status.is_server_error() => return Err(e),
            Err(e) => mark(records, mid, "failed", Some(&e.message)).await?,
        }
    }
    let at = DateTime::now();
    let set =
        doc! { "status": "applied", "appliedAt": at, "appliedBy": &who.email, "created": made };
    set_status(records, org, id, set).await?;
    detail(records, org, id, 1, 25, None).await
}

/// Puts every file this run moved back where it was, and removes the folders the run made once they are empty.
pub async fn rollback(records: &Records, org: &str, id: &str, who: &Viewer) -> ApiResult<Value> {
    let run = run_doc(records, org, id).await?;
    if run.get_str("status") != Ok("applied") {
        return Err(busy("Only a run that was applied can be rolled back."));
    }
    for m in moves_of(records, org, id, "done").await? {
        let (mid, file) = (
            m.get_str("_id").unwrap_or_default(),
            m.get_str("file").unwrap_or_default(),
        );
        let back = async {
            let change = Change {
                folder: Some(m.get_str("from").ok().map(str::to_owned)),
                reason: Some(format!("Rollback of media organizer run {id}")),
                ..Change::default()
            };
            library::change(records, org, file, &change, who)
                .await
                .map(|_| ())
        }
        .await;
        match back {
            Ok(()) => mark(records, mid, "rolled-back", None).await?,
            Err(e) if e.status.is_server_error() => return Err(e),
            Err(e) => mark(records, mid, "failed", Some(&e.message)).await?,
        }
    }
    let made: Vec<String> = run
        .get_array("created")
        .map(|a| {
            a.iter()
                .filter_map(|b| b.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    // Deepest first, so a folder is empty by the time its parent is looked at.
    for folder in made.iter().rev() {
        let tree = Tree::load(records, org).await?;
        let inside = store::files(&records.db)
            .count_documents(doc! { "org": org, "portal": LIBRARY, "folder": folder })
            .await?;
        if inside == 0
            && !tree
                .all()
                .iter()
                .any(|f| f.parent.as_deref() == Some(folder))
        {
            folders::delete(records, org, folder, who).await?;
        }
    }
    let set = doc! { "status": "rolled-back", "rolledBackAt": DateTime::now(), "rolledBackBy": &who.email };
    set_status(records, org, id, set).await?;
    detail(records, org, id, 1, 25, None).await
}

fn count_of(rows: &[Document]) -> BTreeMap<String, BTreeMap<String, i64>> {
    let mut out: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    for d in rows {
        let Ok(key) = d.get_document("_id") else {
            continue;
        };
        let (Ok(run), Ok(status)) = (key.get_str("run"), key.get_str("status")) else {
            continue;
        };
        out.entry(run.to_owned())
            .or_default()
            .insert(status.to_owned(), d.get_i64("n").unwrap_or(0));
    }
    out
}

fn line(d: &Document, counts: Option<&BTreeMap<String, i64>>) -> Value {
    let at = |k: &str| d.get_datetime(k).ok().copied().and_then(iso);
    let n = |s: &str| counts.and_then(|c| c.get(s)).copied().unwrap_or(0);
    json!({
        "id": d.get_str("_id").unwrap_or_default(), "rule": d.get_str("rule").unwrap_or_default(),
        "scope": d.get_str("scope").unwrap_or_default(), "status": d.get_str("status").unwrap_or_default(),
        "dryRun": d.get_bool("dryRun").unwrap_or(true), "by": d.get_str("by").unwrap_or_default(),
        "startedAt": at("startedAt"), "appliedAt": at("appliedAt"), "rolledBackAt": at("rolledBackAt"),
        "counts": { "pending": n("pending"), "done": n("done"), "inPlace": n("in-place"), "failed": n("failed"),
            "rolledBack": n("rolled-back") },
    })
}

/// The runs, newest first, with how many files are in each state, and the ways to organize.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let runs: Vec<Document> = store::coll(&records.db, RUNS)
        .find(doc! { "org": org })
        .sort(doc! { "startedAt": -1 })
        .limit(50)
        .await?
        .try_collect()
        .await?;
    let ids: Vec<&str> = runs.iter().filter_map(|r| r.get_str("_id").ok()).collect();
    let rows: Vec<Document> = store::coll(&records.db, MOVES)
        .aggregate([
            doc! { "$match": { "org": org, "run": { "$in": &ids } } },
            doc! { "$group": { "_id": { "run": "$run", "status": "$status" }, "n": { "$sum": 1_i64 } } },
        ])
        .await?
        .try_collect()
        .await?;
    let counts = count_of(&rows);
    let items: Vec<Value> = runs
        .iter()
        .map(|r| line(r, r.get_str("_id").ok().and_then(|i| counts.get(i))))
        .collect();
    Ok(json!({ "items": items, "rules": rules(), "maxFiles": MAX_FILES }))
}

/// One run with a page of its files (`status` narrows them).
pub async fn detail(
    records: &Records,
    org: &str,
    id: &str,
    page: i64,
    size: i64,
    status: Option<&str>,
) -> ApiResult<Value> {
    if !(1..=100).contains(&size) {
        return Err(ApiError::bad_request("pageSize must be 1 to 100."));
    }
    let run = run_doc(records, org, id).await?;
    let mut filter = doc! { "org": org, "run": id };
    if let Some(s) = status.filter(|s| !s.is_empty()) {
        filter.insert("status", s);
    }
    let moves = store::coll(&records.db, MOVES);
    let total = moves.count_documents(filter.clone()).await?;
    let rows: Vec<Document> = moves
        .find(filter)
        .sort(doc! { "_id": 1 })
        .skip(u64::try_from((page.max(1) - 1) * size).unwrap_or(0))
        .limit(size)
        .await?
        .try_collect()
        .await?;
    let counts: Vec<Document> = moves
        .aggregate([
            doc! { "$match": { "org": org, "run": id } },
            doc! { "$group": { "_id": { "run": "$run", "status": "$status" }, "n": { "$sum": 1_i64 } } },
        ])
        .await?
        .try_collect()
        .await?;
    let by_run = count_of(&counts);
    let mut out = line(&run, by_run.get(id));
    let files: Vec<Value> = rows
        .iter()
        .map(|m| {
            let text = |k: &str| m.get_str(k).ok();
            json!({ "id": text("_id"), "file": text("file"), "name": text("name"), "from": text("fromPath"),
                "to": text("to"), "status": text("status"), "error": text("error") })
        })
        .collect();
    out["files"] = json!(files);
    out["total"] = json!(total);
    out["page"] = json!(page.max(1));
    out["pageSize"] = json!(size);
    Ok(out)
}
