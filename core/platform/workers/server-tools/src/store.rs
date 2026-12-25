//! The folder of the server tools: the backups with a small file about each, the jobs, and the audit log. It is kept
//! outside every database on purpose, so putting an old database back never takes the list of backups or the trail of
//! who did what with it.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Jobs remembered.
const JOBS_KEPT: usize = 100;

#[derive(Debug, Clone)]
pub struct Store {
    pub dir: PathBuf,
}

/// What a backup holds of one database.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub name: String,
    pub collections: u64,
    /// Unknown (0) for a file that was sent here.
    pub documents: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Backup {
    pub id: String,
    /// The compose service it was taken from; for an uploaded file, the one it is meant for.
    pub source: String,
    /// `scheduled`, `manual`, `before-restore` or `uploaded`.
    pub kind: String,
    /// `completed` or `failed`.
    pub status: String,
    /// The name of an uploaded file.
    pub name: String,
    /// Epoch milliseconds.
    pub started_at: i64,
    pub finished_at: i64,
    pub bytes: u64,
    pub sha256: String,
    pub databases: Vec<Held>,
    pub by: String,
    pub reason: String,
    pub error: String,
    /// Whether the file is still there.
    pub file: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub id: String,
    /// `backup`, `restore`, `clone` or `app-build`.
    pub kind: String,
    pub what: String,
    /// `running`, `completed` or `failed`.
    pub status: String,
    pub stage: String,
    pub by: String,
    pub reason: String,
    pub started_at: i64,
    pub finished_at: i64,
    /// Collections finished, of how many.
    pub done: u64,
    pub total: u64,
    pub documents: u64,
    pub bytes: u64,
    pub error: String,
    /// The backup it made or used.
    pub backup: String,
    /// Portals that were running and are stopped while a restore works.
    pub stopped: Vec<String>,
    /// Who ended it before it was done.
    #[serde(default)]
    pub stopped_by: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Line {
    pub at: i64,
    pub by: String,
    pub action: String,
    pub target: String,
    pub reason: String,
    /// `asked`, `done`, `refused` or `failed`.
    pub outcome: String,
    pub detail: String,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// A new id that sorts by time and is safe as a file name.
pub fn new_id() -> String {
    format!("{:013}-{:08x}", now(), rand::random::<u32>())
}

pub fn is_id(id: &str) -> bool {
    (8..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-')
}

fn said(e: std::io::Error) -> String {
    format!("The backup folder cannot be used: {e}")
}

/// Writes a file whole or not at all.
fn put(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let next = path.with_extension("next");
    std::fs::write(&next, text).map_err(said)?;
    std::fs::rename(&next, path).map_err(said)
}

fn read_all<T: serde::de::DeserializeOwned>(dir: &Path) -> Vec<T> {
    let Ok(files) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    files
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok())
        .collect()
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self, String> {
        for part in ["", "jobs", "parts"] {
            std::fs::create_dir_all(dir.join(part)).map_err(said)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(said)?;
        }
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    pub fn archive(&self, id: &str) -> PathBuf {
        self.dir.join([id, "archive", "gz"].join("."))
    }

    /// Where a file grows until it is whole.
    pub fn part(&self, id: &str) -> PathBuf {
        self.dir.join("parts").join(format!("{id}.part"))
    }

    /// Every backup, the newest first.
    pub fn backups(&self) -> Vec<Backup> {
        let mut all: Vec<Backup> = read_all(&self.dir);
        for b in &mut all {
            b.file = self.archive(&b.id).is_file();
        }
        all.sort_by_key(|b| std::cmp::Reverse(b.started_at));
        all
    }

    pub fn backup(&self, id: &str) -> Option<Backup> {
        is_id(id)
            .then(|| self.backups().into_iter().find(|b| b.id == id))
            .flatten()
    }

    pub fn keep_backup(&self, b: &Backup) -> Result<(), String> {
        put(&self.dir.join(format!("{}.json", b.id)), b)
    }

    /// Removes the file; what is known about the backup stays only when `note` is kept.
    pub fn drop_backup(&self, id: &str) -> Result<(), String> {
        for path in [self.archive(id), self.dir.join(format!("{id}.json"))] {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(e)),
                _ => {}
            }
        }
        Ok(())
    }

    /// Jobs, the newest first.
    pub fn jobs(&self) -> Vec<Job> {
        let mut all: Vec<Job> = read_all(&self.dir.join("jobs"));
        all.sort_by_key(|j| std::cmp::Reverse(j.started_at));
        all
    }

    pub fn keep_job(&self, job: &Job) -> Result<(), String> {
        let at = |id: &str| self.dir.join("jobs").join(format!("{id}.json"));
        put(&at(&job.id), job)?;
        for old in self.jobs().iter().skip(JOBS_KEPT) {
            let _ = std::fs::remove_file(at(&old.id));
        }
        Ok(())
    }

    /// One more line of the audit log. An action whose line cannot be written does not happen.
    pub fn audit(&self, line: &Line) -> Result<(), String> {
        let mut text = serde_json::to_vec(line).map_err(|e| e.to_string())?;
        text.push(b'\n');
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("audit.jsonl"))
            .map_err(said)?;
        f.write_all(&text)
            .and_then(|()| f.sync_data())
            .map_err(said)
    }

    /// The last lines of the audit log, the newest first.
    pub fn trail(&self, limit: usize) -> Vec<Line> {
        let text = std::fs::read_to_string(self.dir.join("audit.jsonl")).unwrap_or_default();
        text.lines()
            .rev()
            .filter_map(|l| serde_json::from_str(l).ok())
            .take(limit)
            .collect()
    }

    /// Free and total bytes of the disk, asked of `df`.
    pub async fn room(&self) -> Option<(u64, u64)> {
        room_of(&self.dir).await
    }

    /// Forgets files that never became whole.
    pub fn sweep_parts(&self, older_than_ms: i64) {
        let Ok(files) = std::fs::read_dir(self.dir.join("parts")) else {
            return;
        };
        for f in files.flatten() {
            let made = f
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
            if now() - made >= older_than_ms {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

/// Free and total bytes of the disk a folder is on.
pub async fn room_of(dir: &Path) -> Option<(u64, u64)> {
    let out = tokio::process::Command::new("df")
        .args(["-Pk"])
        .arg(dir)
        .output()
        .await
        .ok()?;
    room_in(&String::from_utf8_lossy(&out.stdout))
}

fn room_in(df: &str) -> Option<(u64, u64)> {
    let row: Vec<&str> = df.lines().nth(1)?.split_whitespace().collect();
    let kb = |i: usize| row.get(i)?.parse::<u64>().ok().map(|n| n * 1024);
    Some((kb(3)?, kb(1)?))
}

/// Which finished scheduled backups are older than the newest `keep` of their database server.
pub fn outdated(all: &[Backup], keep: usize) -> Vec<String> {
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut sorted: Vec<&Backup> = all
        .iter()
        .filter(|b| b.kind == "scheduled" && b.status == "completed")
        .collect();
    sorted.sort_by_key(|b| std::cmp::Reverse(b.started_at));
    sorted
        .into_iter()
        .filter(|b| {
            let n = seen.entry(b.source.as_str()).or_default();
            *n += 1;
            *n > keep.max(1)
        })
        .map(|b| b.id.clone())
        .collect()
}

/// A line of the audit log about now.
pub fn line(
    by: &str,
    action: &str,
    target: &str,
    reason: &str,
    outcome: &str,
    detail: Value,
) -> Line {
    Line {
        at: now(),
        by: by.into(),
        action: action.into(),
        target: target.into(),
        reason: reason.into(),
        outcome: outcome.into(),
        detail: detail.as_str().map_or_else(
            || {
                if detail.is_null() {
                    String::new()
                } else {
                    detail.to_string()
                }
            },
            str::to_owned,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ids_never_leave_the_folder() {
        assert!(is_id(&new_id()));
        for bad in [
            "",
            "../../etc/passwd",
            "short",
            "1700000000000-ABCDEF01",
            "a/b/c/d/e/f",
        ] {
            assert!(!is_id(bad), "{bad}");
        }
    }

    #[test]
    fn free_room_is_read_from_df() {
        let text =
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/vda 100 40 60 40% /\n";
        assert_eq!(room_in(text), Some((60 * 1024, 100 * 1024)));
        assert_eq!(room_in("nothing"), None);
    }

    #[test]
    fn only_old_scheduled_backups_go() {
        let b = |id: &str, kind: &str, source: &str, at: i64, status: &str| Backup {
            id: id.into(),
            kind: kind.into(),
            source: source.into(),
            started_at: at,
            status: status.into(),
            ..Backup::default()
        };
        let all = [
            b("a", "scheduled", "m", 1, "completed"),
            b("b", "scheduled", "m", 2, "completed"),
            b("c", "manual", "m", 0, "completed"),
            b("d", "scheduled", "m", 3, "failed"),
            b("e", "scheduled", "other", 1, "completed"),
        ];
        assert_eq!(outdated(&all, 1), ["a"]);
        assert_eq!(outdated(&all, 0), ["a"], "the newest one always stays");
        assert!(outdated(&all, 2).is_empty());
    }

    #[test]
    fn a_line_keeps_words_and_numbers() {
        assert_eq!(line("a", "b", "c", "d", "done", json!("x")).detail, "x");
        assert_eq!(line("a", "b", "c", "d", "done", Value::Null).detail, "");
        assert_eq!(
            line("a", "b", "c", "d", "done", json!({"n": 1})).detail,
            "{\"n\":1}"
        );
    }
}
