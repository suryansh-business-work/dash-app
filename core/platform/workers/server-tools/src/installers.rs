//! Old installers of the apps: the build puts each version's files in a folder of its own, and nobody took them away.
//! The newest versions keep their files, and so does anything less than a day old (a build may still be sending). An
//! older version keeps its folder with a note of when and why the files went.

use crate::store::now;
use crate::work::{Asker, Tools};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const DAY_MS: i64 = 86_400_000;
const NOTE: &str = "removed.json";

/// `1.12.3` as numbers to compare.
fn version(name: &str) -> Option<(u32, u32, u32)> {
    let mut n = name.split('.').map(|p| p.parse::<u32>().ok());
    let v = (n.next()??, n.next()??, n.next()??);
    n.next().is_none().then_some(v)
}

struct Kept {
    version: (u32, u32, u32),
    name: String,
    path: PathBuf,
    files: Vec<PathBuf>,
    bytes: u64,
    newest: i64,
    removed: Value,
}

fn changed(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

/// The versions in the folder, the newest first, and files that belong to none.
fn scan(dir: &Path) -> (Vec<Kept>, Vec<(PathBuf, u64, i64)>) {
    let (mut all, mut stray) = (Vec::new(), Vec::new());
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // `DirEntry::metadata` does not follow links, so a link never leads out of the folder.
        let Ok(meta) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if meta.is_file() {
            stray.push((e.path(), meta.len(), changed(&meta)));
            continue;
        }
        let Some(v) = version(&name).filter(|_| meta.is_dir()) else {
            continue;
        };
        let mut k = Kept {
            version: v,
            name,
            path: e.path(),
            files: Vec::new(),
            bytes: 0,
            newest: 0,
            removed: Value::Null,
        };
        for f in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
            let Ok(meta) = f.metadata() else { continue };
            if f.file_name() == NOTE {
                k.removed = std::fs::read(f.path())
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or(Value::Null);
            } else if meta.is_file() && f.file_name() != "notes.txt" {
                k.bytes += meta.len();
                k.newest = k.newest.max(changed(&meta));
                k.files.push(f.path());
            }
        }
        all.push(k);
    }
    all.sort_by_key(|k| std::cmp::Reverse(k.version));
    (all, stray)
}

pub fn list(t: &Tools) -> Value {
    let Some(dir) = &t.settings.installers else {
        return json!({ "configured": false, "versions": [], "stray": 0 });
    };
    let (all, stray) = scan(dir);
    let rows: Vec<Value> = all
        .iter()
        .map(|k| json!({ "version": k.name, "files": k.files.len(), "bytes": k.bytes, "at": k.newest, "removed": k.removed }))
        .collect();
    json!({ "configured": true, "versions": rows, "stray": stray.len() })
}

/// Removes the files of all but the newest `keep` versions. The answer says which, and how many bytes came free.
pub fn tidy(t: &Tools, keep: usize, who: &Asker) -> Result<Value, String> {
    let Some(dir) = &t.settings.installers else {
        return Err("No folder of installers is set up on this server.".into());
    };
    let (keep, at) = (keep.clamp(1, 100), now());
    let (all, stray) = scan(dir);
    let old: Vec<&Kept> = all
        .iter()
        .filter(|k| !k.files.is_empty())
        .skip(keep)
        .filter(|k| at - k.newest >= DAY_MS)
        .collect();
    let stray: Vec<_> = stray.iter().filter(|f| at - f.2 >= DAY_MS).collect();
    let names: Vec<&str> = old.iter().map(|k| k.name.as_str()).collect();
    if old.is_empty() && stray.is_empty() {
        return Ok(json!({ "removed": [], "stray": 0, "bytes": 0 }));
    }
    t.audit(
        who,
        "remove-installers",
        &names.join(", "),
        "asked",
        json!({ "keep": keep, "stray": stray.len() }),
    )?;
    let bad = |e: std::io::Error| format!("A file could not be removed: {e}");
    let mut bytes = 0;
    for k in &old {
        let note = json!({ "at": at, "by": who.by, "reason": format!("Only the newest {keep} versions keep their files."), "files": k.files.len(), "bytes": k.bytes });
        std::fs::write(k.path.join(NOTE), note.to_string()).map_err(bad)?;
        for f in &k.files {
            std::fs::remove_file(f).map_err(bad)?;
        }
        bytes += k.bytes;
    }
    for (path, size, _) in &stray {
        std::fs::remove_file(path).map_err(bad)?;
        bytes += size;
    }
    t.audit(
        who,
        "remove-installers",
        &names.join(", "),
        "done",
        json!({ "bytes": bytes }),
    )?;
    Ok(json!({ "removed": names, "stray": stray.len(), "bytes": bytes }))
}
