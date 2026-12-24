//! Taking a backup: `mongodump` runs inside the database's own container, signed in as the container knows how, and
//! what it writes flows into one compressed file here. Also the files people send, and what a file holds.

use crate::docker::{SIGN_IN, why};
use crate::store::{Backup, Held, new_id, now};
use crate::work::{Asker, Shared, Tools};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;

/// Databases MongoDB keeps for itself. They are never put back.
pub const ITS_OWN: [&str; 3] = ["admin", "config", "local"];
const KINDS: [&str; 2] = ["manual", "scheduled"];
/// A piece of an uploaded file at most (nginx lets 26 MB through).
pub const PIECE: usize = 16 * 1024 * 1024;

static DUMPED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"done dumping `?([^`\s.]+)\.([^`\s]+)`? \((\d+) document").ok());
static PRELUDE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"archive prelude `?([^`\s.]+)\.([^`\s]+)`?").ok());

/// `database`, `collection` and the number of documents of a finished line of mongodump.
fn dumped(line: &str) -> Option<(String, u64)> {
    let c = DUMPED.as_ref()?.captures(line)?;
    Some((c[1].to_owned(), c[3].parse().ok()?))
}

fn add(all: &mut BTreeMap<String, Held>, database: &str, documents: u64) {
    if ITS_OWN.contains(&database) {
        return;
    }
    let h = all.entry(database.to_owned()).or_insert_with(|| Held {
        name: database.to_owned(),
        ..Held::default()
    });
    h.collections += 1;
    h.documents += documents;
}

/// Follows what a tool says on its error stream: `each` sees every line, the last ones are kept for a failure.
pub async fn follow(stream: impl AsyncRead + Unpin, mut each: impl FnMut(&str)) -> String {
    let mut lines = BufReader::new(stream).lines();
    let mut last: Vec<String> = Vec::new();
    while let Ok(Some(l)) = lines.next_line().await {
        each(&l);
        last.push(l);
        if last.len() > 20 {
            last.remove(0);
        }
    }
    last.join("\n")
}

/// Waits for a program that has said all it had to say.
pub async fn ended(mut child: Child, said: &str) -> Result<(), String> {
    let status = child.wait().await.map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(why(said))
    }
}

fn disk(e: std::io::Error) -> String {
    format!("The file could not be written: {e}")
}

/// Refuses when the disk would get too full.
async fn enough_room(t: &Tools, source: &str) -> Result<(), String> {
    let last = t
        .store
        .backups()
        .into_iter()
        .find(|b| b.source == source && b.status == "completed")
        .map_or(0, |b| b.bytes);
    let needed = t.settings.spare + last * 3 / 2;
    match t.store.room().await {
        Some((free, _)) if free < needed => Err(format!(
            "The disk has only {} MB free, and a backup needs {} MB. Delete old backups first.",
            free / 1_048_576,
            needed / 1_048_576
        )),
        _ => Ok(()),
    }
}

/// Takes one backup inside the job at work. The answer is its id.
pub async fn take(t: &Tools, source: &str, kind: &str, who: &Asker) -> Result<String, String> {
    let mut b = Backup {
        id: new_id(),
        source: source.into(),
        kind: kind.into(),
        status: "completed".into(),
        started_at: now(),
        by: who.by.clone(),
        reason: who.reason.clone(),
        ..Backup::default()
    };
    let result = dump(t, &mut b).await;
    b.finished_at = now();
    let _ = std::fs::remove_file(t.store.part(&b.id));
    if let Err(e) = result {
        b.status = "failed".into();
        b.error.clone_from(&e);
        b.bytes = 0;
        t.store.keep_backup(&b)?;
        return Err(e);
    }
    t.store.keep_backup(&b)?;
    Ok(b.id)
}

async fn dump(t: &Tools, b: &mut Backup) -> Result<(), String> {
    enough_room(t, &b.source).await?;
    let id = t.docker.running(&t.settings.project, &b.source).await?;
    let script = format!("exec mongodump {SIGN_IN} --archive --gzip");
    let mut child = t
        .docker
        .inside(&id, &script, &[])
        .spawn()
        .map_err(|e| format!("Docker cannot be started: {e}"))?;
    let (Some(mut out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("Docker gives no output.".into());
    };
    let part = t.store.part(&b.id);
    let mut file = tokio::fs::File::create(&part).await.map_err(disk)?;
    let copy = async {
        let (mut hash, mut bytes) = (Sha256::new(), 0_u64);
        let mut piece = vec![0_u8; 256 * 1024];
        loop {
            let n = out.read(&mut piece).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hash.update(&piece[..n]);
            file.write_all(&piece[..n]).await.map_err(disk)?;
            bytes += n as u64;
            t.step(|j| j.bytes = bytes);
        }
        file.sync_all().await.map_err(disk)?;
        Ok::<_, String>((hex::encode(hash.finalize()), bytes))
    };
    let mut held: BTreeMap<String, Held> = BTreeMap::new();
    let listen = follow(err, |l| {
        if let Some((database, n)) = dumped(l) {
            t.step(|j| {
                j.done += 1;
                j.documents += n;
                j.stage = format!("Copying {database}");
            });
            add(&mut held, &database, n);
        }
    });
    let (copied, said) = tokio::join!(copy, listen);
    let (sha256, bytes) = copied?;
    ended(child, &said).await?;
    if held.is_empty() {
        return Err("There is nothing to back up: the database is empty.".into());
    }
    std::fs::rename(&part, t.store.archive(&b.id)).map_err(disk)?;
    b.sha256 = sha256;
    b.bytes = bytes;
    b.databases = held.into_values().collect();
    Ok(())
}

/// Starts a backup and leaves; the job tells how it goes.
pub fn start(t: &Shared, source: &str, kind: &str, who: Asker) -> Result<String, String> {
    if !t.settings.databases.iter().any(|d| d == source) || !KINDS.contains(&kind) {
        return Err("There is no such database here.".into());
    }
    let job = t.begin("backup", source, &who)?;
    let (t, source, kind) = (t.clone(), source.to_owned(), kind.to_owned());
    tokio::spawn(async move {
        let result = take(&t, &source, &kind, &who).await;
        if let Ok(id) = &result {
            t.step(|j| j.backup.clone_from(id));
        }
        t.end(&who, result.map(|_| ()));
    });
    Ok(job.id)
}

/// The SHA-256 of a file.
pub async fn sum(path: &Path) -> Result<String, String> {
    let mut f = tokio::fs::File::open(path)
        .await
        .map_err(|_| "The file of this backup is not there any more.".to_owned())?;
    let mut hash = Sha256::new();
    let mut piece = vec![0_u8; 256 * 1024];
    loop {
        let n = f.read(&mut piece).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(hex::encode(hash.finalize()));
        }
        hash.update(&piece[..n]);
    }
}

/// Sends a file into a program inside the container and follows what it says.
pub async fn feed(mut child: Child, path: &Path, each: impl FnMut(&str)) -> Result<(), String> {
    let (Some(mut into), Some(err)) = (child.stdin.take(), child.stderr.take()) else {
        return Err("Docker takes no input.".into());
    };
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| "The file of this backup is not there any more.".to_owned())?;
    let send = async {
        // A tool that has seen enough closes its end; its own words say whether that was well.
        let _ = tokio::io::copy(&mut file, &mut into).await;
        drop(into);
    };
    let ((), said) = tokio::join!(send, follow(err, each));
    ended(child, &said).await
}

/// Reads what an archive holds without writing anything, and fails for a file that is no backup.
pub async fn look_inside(t: &Tools, source: &str, path: &Path) -> Result<Vec<Held>, String> {
    let whole = tokio::process::Command::new("gzip")
        .arg("-t")
        .arg(path)
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if !whole.status.success() {
        return Err("This is not a whole backup file: it cannot be unpacked.".into());
    }
    let id = t.docker.running(&t.settings.project, source).await?;
    let script = format!("exec mongorestore {SIGN_IN} --archive --gzip --dryRun -vv");
    let child = t
        .docker
        .inside(&id, &script, &[])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Docker cannot be started: {e}"))?;
    let mut held = BTreeMap::new();
    feed(child, path, |l| {
        if let Some(c) = PRELUDE.as_ref().and_then(|r| r.captures(l)) {
            add(&mut held, &c[1], 0);
        }
    })
    .await
    .map_err(|e| format!("This is not a MongoDB backup: {e}"))?;
    if held.is_empty() {
        return Err("This backup holds no database that can be put back.".into());
    }
    Ok(held.into_values().collect())
}

/// Adds one piece of a file being sent. Pieces come in order, and one that came before is not added twice.
pub fn add_piece(t: &Tools, id: &str, at: u64, bytes: &[u8]) -> Result<u64, String> {
    use std::io::Write as _;
    if bytes.is_empty() || bytes.len() > PIECE {
        return Err("Send the file in pieces of at most 16 MB.".into());
    }
    let path = t.store.part(id);
    let have = std::fs::metadata(&path).map_or(0, |m| m.len());
    if at + bytes.len() as u64 <= have {
        return Ok(have);
    }
    if at != have {
        return Err("A piece of the file is missing. Send it again from the start.".into());
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(disk)?;
    f.write_all(bytes).map_err(disk)?;
    Ok(have + bytes.len() as u64)
}

/// A file that has arrived becomes a backup, when it is one.
pub async fn finish_upload(
    t: &Tools,
    id: &str,
    source: &str,
    name: &str,
    size: u64,
    who: &Asker,
) -> Result<Backup, String> {
    let part = t.store.part(id);
    let have = std::fs::metadata(&part).map_or(0, |m| m.len());
    if have == 0 || have != size {
        return Err("The file did not arrive whole. Send it again.".into());
    }
    let databases = match look_inside(t, source, &part).await {
        Ok(d) => d,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    let b = Backup {
        id: id.into(),
        source: source.into(),
        kind: "uploaded".into(),
        status: "completed".into(),
        name: name
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | '"'))
            .take(120)
            .collect(),
        started_at: now(),
        finished_at: now(),
        bytes: have,
        sha256: sum(&part).await?,
        databases,
        by: who.by.clone(),
        reason: who.reason.clone(),
        file: true,
        ..Backup::default()
    };
    std::fs::rename(&part, t.store.archive(id)).map_err(disk)?;
    t.store.keep_backup(&b)?;
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_mongodump_are_read() {
        let line = "2026-12-24T16:33:01.142+0000\tdone dumping `portal_a.t.u` (12 documents)";
        assert_eq!(dumped(line), Some(("portal_a".into(), 12)));
        assert_eq!(
            dumped("done dumping portal_a.t (1 document)"),
            Some(("portal_a".into(), 1))
        );
        assert_eq!(dumped("writing `portal_a.t` to `archive on stdout`"), None);
        let mut all = BTreeMap::new();
        for (d, n) in [("portal_a", 2), ("admin", 9), ("portal_a", 3)] {
            add(&mut all, d, n);
        }
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all["portal_a"].collections, all["portal_a"].documents),
            (2, 5)
        );
    }
}
