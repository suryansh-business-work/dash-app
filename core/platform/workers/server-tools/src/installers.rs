//! The files of the apps, `<folder>/<app>/<version>/`: what is there, sending one of them, and removing old ones. The newest
//! versions keep their files, and so does anything less than a day old (a build may still be sending). An older version
//! keeps its folder with a note of when and why the files went.

use crate::apps::{APPS, App, find};
use crate::store::now;
use crate::work::{Asker, Tools};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const DAY_MS: i64 = 86_400_000;
const NOTE: &str = "removed.json";
/// Who built a version, why, when, and the SHA-256 of its file.
pub const ABOUT: &str = "build.json";
pub const LOG: &str = "build.log";

pub type Version = (u32, u32, u32);

/// `1.12.3` as numbers to compare.
pub fn version(name: &str) -> Option<Version> {
    let mut n = name.split('.').map(|p| p.parse::<u32>().ok());
    let v = (n.next()??, n.next()??, n.next()??);
    // Only the one way to write it: no plus sign and no zeros in front.
    (n.next().is_none() && format!("{}.{}.{}", v.0, v.1, v.2) == name).then_some(v)
}

struct File {
    name: String,
    path: PathBuf,
    bytes: u64,
}

struct Kept {
    app: &'static App,
    version: Version,
    name: String,
    path: PathBuf,
    /// What people install.
    files: Vec<File>,
    newest: i64,
    about: Value,
    removed: Value,
}

impl Kept {
    fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }
}

fn changed(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

fn read(path: &Path) -> Value {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}

/// The versions of one app, the newest first, and files that belong to none.
fn scan(root: &Path, app: &'static App) -> (Vec<Kept>, Vec<(PathBuf, u64, i64)>) {
    let (mut all, mut stray) = (Vec::new(), Vec::new());
    for e in std::fs::read_dir(root.join(app.id))
        .into_iter()
        .flatten()
        .flatten()
    {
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
            app,
            version: v,
            name,
            path: e.path(),
            files: Vec::new(),
            newest: 0,
            about: read(&e.path().join(ABOUT)),
            removed: read(&e.path().join(NOTE)),
        };
        for f in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
            let Ok(meta) = f.metadata() else { continue };
            let name = f.file_name().to_string_lossy().into_owned();
            if meta.is_file() && ![NOTE, ABOUT, LOG, "notes.txt"].contains(&name.as_str()) {
                k.newest = k.newest.max(changed(&meta));
                k.files.push(File {
                    name,
                    path: f.path(),
                    bytes: meta.len(),
                });
            }
        }
        k.files.sort_by(|a, b| a.name.cmp(&b.name));
        all.push(k);
    }
    all.sort_by_key(|k| std::cmp::Reverse(k.version));
    (all, stray)
}

/// The newest version there ever was of an app, also when its files are gone.
pub fn newest(root: &Path, app: &'static App) -> Option<Version> {
    scan(root, app).0.first().map(|k| k.version)
}

fn shown(k: &Kept) -> Value {
    // The checksums beside the installers are theirs, not files to install.
    let files: Vec<Value> = k
        .files
        .iter()
        .filter(|f| !f.name.ends_with(".sha256"))
        .map(|f| json!({ "name": f.name, "bytes": f.bytes }))
        .collect();
    json!({ "version": k.name, "files": files, "bytes": k.bytes(), "at": k.newest, "by": k.about["by"], "sha256": k.about["sha256"], "removed": k.removed })
}

pub fn list(t: &Tools) -> Value {
    let Some(root) = &t.settings.installers else {
        return json!({ "configured": false, "builder": false, "apps": [], "stray": 0, "job": null, "last": null });
    };
    let mut stray = 0;
    let apps: Vec<Value> = APPS
        .iter()
        .map(|app| {
            let (all, loose) = scan(root, app);
            stray += loose.len();
            let mut a = app.shown();
            a["versions"] = all.iter().map(shown).collect();
            a
        })
        .collect();
    let ours = |j: &crate::store::Job| j.kind == crate::builds::KIND;
    let job = t.current().filter(ours);
    let mut ended = t.store.jobs().into_iter();
    let last = ended.find(|j| ours(j) && j.status != "running");
    json!({ "configured": true, "builder": t.settings.builder.is_some(), "apps": apps, "stray": stray, "job": job, "last": last })
}

/// A file to send, by the names the list gave: anything else is not there.
pub fn file(t: &Tools, app: &str, version: &str, name: &str) -> Option<(PathBuf, u64)> {
    let (all, _) = scan(t.settings.installers.as_ref()?, find(app)?);
    let kept = all.into_iter().find(|k| k.name == version)?;
    let f = kept.files.into_iter().find(|f| f.name == name)?;
    Some((f.path, f.bytes))
}

/// Removes the files of all but the newest `keep` versions of each app. The answer says which, and how many bytes came free.
pub fn tidy(t: &Tools, keep: usize, who: &Asker) -> Result<Value, String> {
    let Some(root) = &t.settings.installers else {
        return Err("No folder of installers is set up on this server.".into());
    };
    let (keep, at) = (keep.clamp(1, 100), now());
    let (mut old, mut loose) = (Vec::new(), Vec::new());
    for app in &APPS {
        let (all, stray) = scan(root, app);
        old.extend(
            all.into_iter()
                .filter(|k| !k.files.is_empty())
                .skip(keep)
                .filter(|k| at - k.newest >= DAY_MS),
        );
        loose.extend(stray.into_iter().filter(|f| at - f.2 >= DAY_MS));
    }
    let names: Vec<String> = old
        .iter()
        .map(|k| format!("{} {}", k.app.name, k.name))
        .collect();
    if old.is_empty() && loose.is_empty() {
        return Ok(json!({ "removed": [], "stray": 0, "bytes": 0 }));
    }
    t.audit(
        who,
        "remove-installers",
        &names.join(", "),
        "asked",
        json!({ "keep": keep, "stray": loose.len() }),
    )?;
    let bad = |e: std::io::Error| format!("A file could not be removed: {e}");
    let mut bytes = 0;
    for k in &old {
        let note = json!({ "at": at, "by": who.by, "reason": format!("Only the newest {keep} versions keep their files."), "files": k.files.len(), "bytes": k.bytes() });
        std::fs::write(k.path.join(NOTE), note.to_string()).map_err(bad)?;
        for f in &k.files {
            std::fs::remove_file(&f.path).map_err(bad)?;
        }
        bytes += k.bytes();
    }
    for (path, size, _) in &loose {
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
    Ok(json!({ "removed": names, "stray": loose.len(), "bytes": bytes }))
}
