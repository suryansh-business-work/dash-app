//! Putting databases of a backup back. The order never changes: check the file, take a backup of how things are now,
//! stop the portals of these databases, empty them, put the old data in, start the portals again. Whatever goes wrong,
//! the portals are started, and the job names the backup that was taken first.

use crate::backup::{ITS_OWN, feed, sum, take};
use crate::docker::SIGN_IN;
use crate::settings::plain;
use crate::store::Backup;
use crate::work::{Asker, Shared, Tools};
use regex::Regex;
use std::sync::LazyLock;

static FINISHED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"finished restoring `?([^`\s.]+)\.[^`\s]+`? \((\d+) document").ok()
});

/// What has to be typed to put these databases back.
pub fn phrase(databases: &[String]) -> String {
    match databases {
        [one] => one.clone(),
        many => format!("restore {} databases", many.len()),
    }
}

/// The compose service of the portal that keeps this database.
fn portal_of(database: &str) -> Option<String> {
    database
        .strip_prefix("portal_")
        .map(|id| format!("portal-{id}"))
}

fn check(t: &Tools, b: &Backup, databases: &[String], typed: &str) -> Result<(), String> {
    if b.status != "completed" || !b.file {
        return Err("This backup has no file to put back.".into());
    }
    if !t.settings.databases.contains(&b.source) {
        return Err("The database this backup belongs to is not on this server any more.".into());
    }
    if databases.is_empty() {
        return Err("Choose at least one database.".into());
    }
    let inside = |d: &String| {
        plain(d) && !ITS_OWN.contains(&d.as_str()) && b.databases.iter().any(|h| h.name == *d)
    };
    if let Some(bad) = databases.iter().find(|d| !inside(d)) {
        return Err(format!("\"{bad}\" is not in this backup."));
    }
    if typed != phrase(databases) {
        return Err(format!("Type \"{}\" to confirm.", phrase(databases)));
    }
    Ok(())
}

pub fn start(
    t: &Shared,
    b: Backup,
    databases: Vec<String>,
    typed: &str,
    who: Asker,
) -> Result<String, String> {
    check(t, &b, &databases, typed)?;
    let what = format!("{} from backup {}", databases.join(", "), b.id);
    let job = t.begin("restore", &what, &who)?;
    let t = t.clone();
    tokio::spawn(async move {
        let result = run(&t, &b, &databases, &who).await;
        t.end(&who, result);
    });
    Ok(job.id)
}

async fn run(t: &Tools, b: &Backup, databases: &[String], who: &Asker) -> Result<(), String> {
    let path = t.store.archive(&b.id);
    t.stage("Checking the file");
    if sum(&path).await? != b.sha256 {
        return Err("The file changed since it was made. Nothing was touched.".into());
    }
    t.stage("Taking a backup of how things are now");
    let first = take(t, &b.source, "before-restore", who)
        .await
        .map_err(|e| {
            format!("No backup of how things are now could be taken, so nothing was touched. {e}")
        })?;
    t.step(|j| {
        j.backup.clone_from(&first);
        j.done = 0;
        j.documents = 0;
        j.bytes = 0;
        j.total = b
            .databases
            .iter()
            .filter(|h| databases.contains(&h.name))
            .map(|h| h.collections)
            .sum();
    });
    let stopped = stop_portals(t, databases).await;
    let result = match &stopped {
        Ok(_) => put_back(t, b, databases).await,
        Err(e) => Err(e.clone()),
    };
    let late = start_portals(t).await;
    let result = result.map_err(|e| {
        format!("{e} How things were before is in backup {first}: put that one back if something is missing.")
    });
    match (result, late.is_empty()) {
        (Ok(()), true) => Ok(()),
        (Ok(()), false) => Err(format!(
            "The data is back, but these did not start: {}.",
            late.join(", ")
        )),
        (Err(e), true) => Err(e),
        (Err(e), false) => Err(format!("{e} These did not start: {}.", late.join(", "))),
    }
}

/// Stops the running portals of these databases; each is written down before it is stopped.
async fn stop_portals(t: &Tools, databases: &[String]) -> Result<(), String> {
    for service in databases.iter().filter_map(|d| portal_of(d)) {
        if t.docker
            .running(&t.settings.project, &service)
            .await
            .is_err()
        {
            continue;
        }
        t.stage(format!("Stopping {service}"));
        t.step(|j| j.stopped.push(service.clone()));
        t.save_job()?;
        t.switch(&service, "stop").await?;
    }
    Ok(())
}

/// Starts them again; the answer names those that did not.
async fn start_portals(t: &Tools) -> Vec<String> {
    let stopped = t.current().map(|j| j.stopped).unwrap_or_default();
    let mut late = Vec::new();
    for service in stopped {
        t.stage(format!("Starting {service}"));
        if t.switch(&service, "start").await.is_err() {
            late.push(service);
        }
    }
    late
}

async fn put_back(t: &Tools, b: &Backup, databases: &[String]) -> Result<(), String> {
    let id = t.docker.running(&t.settings.project, &b.source).await?;
    t.stage("Emptying the databases");
    // The users of a database live in `admin`, so dropping it does not lock its portal out.
    let script = format!(
        r#"exec mongosh --quiet {SIGN_IN} --eval "const names = process.env.NAMES.split(','); for (const n of names) db.getSiblingDB(n).dropDatabase();""#
    );
    let script = format!("NAMES=\"$1\"; export NAMES; {script}");
    let out = t
        .docker
        .inside(&id, &script, &[&databases.join(",")])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(crate::docker::why(&String::from_utf8_lossy(&out.stderr)));
    }
    t.stage("Putting the data back");
    let script =
        format!("exec mongorestore {SIGN_IN} --archive --gzip --drop --stopOnError \"$@\"");
    let included: Vec<String> = databases
        .iter()
        .map(|d| format!("--nsInclude={d}.*"))
        .collect();
    let args: Vec<&str> = included.iter().map(String::as_str).collect();
    let child = t
        .docker
        .inside(&id, &script, &args)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Docker cannot be started: {e}"))?;
    feed(child, &t.store.archive(&b.id), |l| {
        if let Some(c) = FINISHED.as_ref().and_then(|r| r.captures(l)) {
            let n: u64 = c[2].parse().unwrap_or(0);
            t.step(|j| {
                j.done += 1;
                j.documents += n;
                j.stage = format!("Putting {} back", &c[1]);
            });
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_names_what_is_lost() {
        assert_eq!(phrase(&["portal_crm".into()]), "portal_crm");
        assert_eq!(phrase(&["a".into(), "b".into()]), "restore 2 databases");
        assert_eq!(portal_of("portal_crm").as_deref(), Some("portal-crm"));
        assert_eq!(portal_of("standards-portal"), None);
    }
}
