//! Copying production data to the staging database, masked. The data is masked inside the production database's own
//! container (`mask.js`), before it goes anywhere: names, addresses, phone numbers, free words, files and secrets never
//! reach staging. Which container is staging is set on the server, and it must also carry the label
//! [`STAGING_LABEL`]: a wrong name in a settings file alone cannot overwrite a live database.

use crate::backup::{ITS_OWN, ended, follow};
use crate::docker::SIGN_IN;
use crate::settings::{STAGING_LABEL, plain};
use crate::work::{Asker, Shared, Tools};
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::task::JoinHandle;

/// What has to be typed to replace the staging data.
pub const PHRASE: &str = "replace staging";
const MASK: &str = include_str!("mask.js");
/// Words of the definitions at most, and how long one is: enough for every portal, small enough for a command.
const KNOWN_BYTES: usize = 90_000;

/// Whether there is a staging database to copy to, or why not.
pub async fn target(t: &Tools) -> Result<String, String> {
    let Some((project, service)) = &t.settings.staging else {
        return Err("No staging database is set up on this server.".into());
    };
    let id = t.docker.running(project, service).await?;
    if !t.docker.has_label(&id, STAGING_LABEL).await? {
        return Err(format!(
            "{project}/{service} does not carry the label {STAGING_LABEL}, so nothing is copied over it."
        ));
    }
    let own = t
        .docker
        .find(&t.settings.project, &t.settings.databases[0])
        .await?;
    if own.as_deref() == Some(id.as_str()) {
        return Err("The staging database is the production database itself.".into());
    }
    Ok(id)
}

/// The databases of a server, with their size.
pub async fn databases(t: &Tools, service: &str) -> Result<Vec<Value>, String> {
    let id = t.docker.running(&t.settings.project, service).await?;
    let script = format!(
        "exec mongosh --quiet {SIGN_IN} --eval 'print(JSON.stringify(db.adminCommand({{listDatabases: 1}}).databases.map((d) => ({{name: d.name, bytes: Number(d.sizeOnDisk)}}))))'"
    );
    let out = tokio::time::timeout(
        crate::docker::SHORT,
        t.docker.inside(&id, &script, &[]).output(),
    )
    .await
    .map_err(|_| "The database took too long to answer.".to_owned())?
    .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(crate::docker::why(&String::from_utf8_lossy(&out.stderr)));
    }
    let all: Vec<Value> = serde_json::from_slice(&out.stdout)
        .map_err(|_| "The database's answer cannot be read.".to_owned())?;
    Ok(all
        .into_iter()
        .filter(|d| d["name"].as_str().is_some_and(|n| !ITS_OWN.contains(&n)))
        .collect())
}

pub fn start(
    t: &Shared,
    databases: Vec<String>,
    known: Vec<String>,
    typed: &str,
    who: Asker,
) -> Result<String, String> {
    if t.settings.staging.is_none() {
        return Err("No staging database is set up on this server.".into());
    }
    if databases.is_empty()
        || databases
            .iter()
            .any(|d| !plain(d) || ITS_OWN.contains(&d.as_str()))
    {
        return Err("Choose at least one database.".into());
    }
    if typed != PHRASE {
        return Err(format!("Type \"{PHRASE}\" to confirm."));
    }
    let job = t.begin("clone", &databases.join(", "), &who)?;
    let t = t.clone();
    tokio::spawn(async move {
        let result = run(&t, &databases, &known).await;
        t.end(&who, result);
    });
    Ok(job.id)
}

async fn run(t: &Tools, databases: &[String], known: &[String]) -> Result<(), String> {
    let to = target(t).await?;
    let from = t
        .docker
        .running(&t.settings.project, &t.settings.databases[0])
        .await?;
    for d in databases {
        t.stage(format!("Copying {d}"));
        one(t, &from, &to, d, known).await.map_err(|e| {
            format!("{d}: {e} This database is only partly filled on staging; run the copy again.")
        })?;
    }
    Ok(())
}

/// The words the mask lets through, as many as fit.
fn words(known: &[String]) -> String {
    let mut room = KNOWN_BYTES;
    let some: Vec<&String> = known
        .iter()
        .filter(|w| !w.contains('@'))
        .take_while(|w| {
            let fits = w.len() + 4 < room;
            room = room.saturating_sub(w.len() + 4);
            fits
        })
        .collect();
    json!(some).to_string()
}

/// One collection being written on staging.
struct Import {
    child: Child,
    into: ChildStdin,
    said: JoinHandle<String>,
}

async fn open(t: &Tools, to: &str, database: &str, collection: &str) -> Result<Import, String> {
    let script = format!(
        "exec mongoimport {SIGN_IN} --db \"$1\" --collection \"$2\" --type json --stopOnError"
    );
    let mut child = t
        .docker
        .inside(to, &script, &[database, collection])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("Docker cannot be started: {e}"))?;
    let (Some(into), Some(err)) = (child.stdin.take(), child.stderr.take()) else {
        return Err("Docker takes no input.".into());
    };
    let said = tokio::spawn(follow(err, |_| {}));
    Ok(Import { child, into, said })
}

async fn close(import: Option<Import>) -> Result<(), String> {
    let Some(Import { child, into, said }) = import else {
        return Ok(());
    };
    drop(into);
    let said = said.await.map_err(|e| e.to_string())?;
    ended(child, &said).await
}

/// Empties the collections on staging, and keeps them with their indexes.
async fn empty(t: &Tools, to: &str, database: &str) -> Result<(), String> {
    let script = format!(
        "NAME=\"$1\"; export NAME; exec mongosh --quiet {SIGN_IN} --eval 'const d = db.getSiblingDB(process.env.NAME); for (const c of d.getCollectionInfos({{type: \"collection\"}})) if (!c.name.startsWith(\"system.\")) d.getCollection(c.name).deleteMany({{}});'"
    );
    let out = t
        .docker
        .inside(to, &script, &[database])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(crate::docker::why(&String::from_utf8_lossy(&out.stderr)))
    }
}

async fn one(
    t: &Tools,
    from: &str,
    to: &str,
    database: &str,
    known: &[String],
) -> Result<(), String> {
    empty(t, to, database).await?;
    let script = format!("exec mongosh --quiet --norc {SIGN_IN} --eval \"$1\"");
    let mask = format!(
        "const KNOWN = {}; const DATABASE = {};\n{MASK}",
        words(known),
        json!(database)
    );
    let mut reader = t
        .docker
        .inside(from, &script, &[&mask])
        .spawn()
        .map_err(|e| format!("Docker cannot be started: {e}"))?;
    let (Some(out), Some(err)) = (reader.stdout.take(), reader.stderr.take()) else {
        return Err("Docker gives no output.".into());
    };
    let said = tokio::spawn(follow(err, |_| {}));
    let mut lines = BufReader::with_capacity(1 << 20, out).lines();
    let mut import: Option<Import> = None;
    let mut whole = false;
    while let Some(l) = lines.next_line().await.map_err(|e| e.to_string())? {
        if let Some(name) = l.strip_prefix("#collection ") {
            close(import.take()).await?;
            let name: String = serde_json::from_str(name).map_err(|e| e.to_string())?;
            import = Some(open(t, to, database, &name).await?);
            t.step(|j| {
                j.done += 1;
                j.stage = format!("Copying {database}, {name}");
            });
        } else if l == "#end" {
            whole = true;
        } else if let Some(i) = import.as_mut().filter(|_| l.starts_with('{')) {
            let sent = async {
                i.into.write_all(l.as_bytes()).await?;
                i.into.write_all(b"\n").await
            };
            if sent.await.is_err() {
                // The import ended early: its own words say why.
                close(import.take()).await?;
                return Err("The staging database stopped taking data.".into());
            }
            t.step(|j| {
                j.documents += 1;
                j.bytes += l.len() as u64;
            });
        }
    }
    close(import.take()).await?;
    let said = said.await.map_err(|e| e.to_string())?;
    ended(reader, &said).await?;
    if whole {
        Ok(())
    } else {
        Err("Reading stopped before the end.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_let_through_hold_no_address_and_fit() {
        let known: Vec<String> = ["active", "a@b.co", "leads"].map(str::to_owned).to_vec();
        assert_eq!(words(&known), r#"["active","leads"]"#);
        let many: Vec<String> = (0..50_000).map(|i| format!("word-{i}")).collect();
        assert!(words(&many).len() <= KNOWN_BYTES);
    }
}
