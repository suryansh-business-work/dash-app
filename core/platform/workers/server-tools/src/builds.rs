//! Builds the Android apps on this server, one after the other, in a container of the app builder
//! (`core/platform/app-builder`) that may use only so much memory and processor. The APK goes to
//! `<folder>/<app>/<version>/`, with who asked for it, its SHA-256 and what the build said.

use crate::apps::{APPS, App, Made, find};
use crate::docker::Docker;
use crate::installers::{ABOUT, LOG, Version, newest, version};
use crate::redact;
use crate::store::now;
use crate::work::{Asker, Shared, Tools};
use serde_json::json;
use std::path::Path;
use std::time::Duration;

pub const KIND: &str = "app-build";
/// The first build of all fetches Gradle's libraries and the Android tools.
const PATIENCE: Duration = Duration::from_secs(60 * 60);
const FETCH: Duration = Duration::from_secs(20 * 60);
/// Each part of a version, so that the build number grows with it.
const MOST: u32 = 999;

fn name(v: Version) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

/// The number phones compare: higher for every newer version.
fn number(v: Version) -> u32 {
    v.0 * 1_000_000 + v.1 * 1_000 + v.2
}

/// What the next build of an app is called: the wish, or one after the newest.
fn next(root: &Path, app: &'static App, wish: &str) -> Result<Version, String> {
    let last = newest(root, app);
    let v = if wish.is_empty() {
        last.map_or((1, 0, 0), |(a, b, c)| (a, b, c + 1))
    } else {
        version(wish).ok_or("Use a version such as 1.2.0.")?
    };
    if v == (0, 0, 0) || [v.0, v.1, v.2].iter().any(|n| *n > MOST) {
        return Err(format!(
            "Each part of a version goes up to {MOST}, and the first one is 0.0.1."
        ));
    }
    match last {
        Some(l) if v <= l => Err(format!(
            "{} already has {}: a phone takes only a newer version.",
            app.name,
            name(l)
        )),
        _ => Ok(v),
    }
}

/// Memory nobody uses, in megabytes, as the kernel of the server counts it.
fn free_memory(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))?;
    Some(line.split_whitespace().next()?.parse::<u64>().ok()? / 1024)
}

fn enough_memory(t: &Tools) -> Result<(), String> {
    let need = t.settings.builder_memory;
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    match free_memory(&text) {
        Some(free) if free < need => Err(format!(
            "A build needs {need} MB of free memory and the server has {free} MB. Everything else would become slow, so it was not started."
        )),
        _ => Ok(()),
    }
}

fn container(t: &Tools) -> String {
    format!("{}-{KIND}", t.settings.project)
}

/// Starts building these apps, or every app that is built here when none is named.
pub fn start(t: &Shared, ids: &[String], wish: &str, who: Asker) -> Result<String, String> {
    let (Some(root), Some(_)) = (&t.settings.installers, &t.settings.builder) else {
        return Err("Building apps is not set up on this server.".into());
    };
    let apps: Vec<&'static App> = if ids.is_empty() {
        APPS.iter().filter(|a| a.is_built_here()).collect()
    } else {
        ids.iter()
            .map(|id| {
                find(id)
                    .filter(|a| a.is_built_here())
                    .ok_or_else(|| "This app is not built on this server.".to_owned())
            })
            .collect::<Result<_, _>>()?
    };
    let mut plan: Vec<(&'static App, Version)> = Vec::new();
    for app in apps {
        if !plan.iter().any(|(a, _)| a.id == app.id) {
            plan.push((app, next(root, app, wish)?));
        }
    }
    enough_memory(t)?;
    let what: Vec<String> = plan
        .iter()
        .map(|(a, v)| format!("{} {}", a.name, name(*v)))
        .collect();
    let job = t.begin(KIND, &what.join(", "), &who)?;
    t.step(|j| j.total = plan.len() as u64);
    let t = t.clone();
    tokio::spawn(async move {
        let result = all(&t, &plan, &who).await;
        t.end(&who, result);
    });
    Ok(job.id)
}

/// Ends the build at work, for good.
pub async fn stop(t: &Tools, who: &Asker) -> Result<(), String> {
    if t.current().is_none_or(|j| j.kind != KIND) {
        return Err("No app is being built.".into());
    }
    t.audit(who, "stop-build", "", "done", json!(null))?;
    t.step(|j| j.stopped_by.clone_from(&who.by));
    // A container that is only just being made is not there yet: asked again until the job has seen that it is over.
    for _ in 0..40 {
        remove(t).await;
        if t.current().is_none_or(|j| j.kind != KIND) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Ok(())
}

/// Takes the container of a build away, also one that a restart of this program left behind.
pub async fn remove(t: &Tools) {
    let _ = t.docker.ask(&["rm", "-f", &container(t)]).await;
}

fn stopped(t: &Tools) -> Result<(), String> {
    match t.current().map(|j| j.stopped_by) {
        Some(by) if !by.is_empty() => Err(format!("Stopped by {by}.")),
        _ => Ok(()),
    }
}

/// The builder's image, fetched when this server does not have it: a deploy removes images that no container uses.
async fn image(t: &Tools) -> Result<String, String> {
    let name = t.settings.builder.clone().unwrap_or_default();
    let look = ["image", "inspect", "--format", "{{.Id}}", &name];
    if t.docker.ask(&look).await.is_err() {
        t.stage("Fetching the build tools");
        t.docker
            .both(&["pull", "--quiet", &name], FETCH)
            .await
            .map_err(|e| format!("The build tools could not be fetched: {e}"))?;
    }
    Ok(t.docker.ask(&look).await?.trim().to_owned())
}

async fn all(t: &Tools, plan: &[(&'static App, Version)], who: &Asker) -> Result<(), String> {
    let need = t.settings.builder_room.saturating_add(t.settings.spare);
    let root = t.settings.installers.as_deref().unwrap_or(Path::new("/"));
    if let Some((free, _)) = crate::store::room_of(root).await
        && free < need
    {
        return Err(
            "The disk has no room for a build. Remove old installers or backups first.".into(),
        );
    }
    let image = image(t).await?;
    let mut failed = Vec::new();
    for (n, (app, v)) in plan.iter().enumerate() {
        stopped(t)?;
        let label = format!("{} {}", app.name, name(*v));
        t.stage(format!("Building {label} ({} of {})", n + 1, plan.len()));
        let made = one(t, root, app, *v, &image, who).await;
        stopped(t)?;
        match made {
            Ok(()) => t.step(|j| j.done += 1),
            Err(e) => failed.push(format!("{label}: {e}")),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

/// What went wrong, out of a long log: Gradle says it under a heading of its own.
fn reason(log: &str) -> String {
    let told = log
        .split_once("* What went wrong:")
        .map(|(_, t)| t.split("\n* Try:").next().unwrap_or_default());
    match told.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => redact::clean(t).chars().take(500).collect(),
        None => crate::docker::why(log),
    }
}

async fn one(
    t: &Tools,
    root: &Path,
    app: &'static App,
    v: Version,
    image: &str,
    who: &Asker,
) -> Result<(), String> {
    let bad = |e: std::io::Error| format!("The folder of the app cannot be used: {e}");
    let folder = root.join(app.id);
    let work = folder.join(".build");
    if work.exists() {
        std::fs::remove_dir_all(&work).map_err(bad)?;
    }
    std::fs::create_dir_all(&work).map_err(bad)?;
    remove(t).await;
    let result = run(&t.docker, &args(t, app, v, image)).await;
    if result.is_err() {
        remove(t).await;
    }
    let (worked, log) = result?;
    let log = redact::clean(&log);
    std::fs::write(work.join(LOG), &log).map_err(bad)?;
    if !worked {
        // Kept until the next build of this app, for whoever looks on the server.
        return Err(reason(&log));
    }
    let apk = work.join("app.apk");
    if !is_archive(&apk) {
        return Err("The build made no app.".into());
    }
    let sha256 = crate::backup::sum(&apk).await?;
    let bytes = std::fs::metadata(&apk).map_err(bad)?.len();
    let about = json!({ "app": app.id, "version": name(v), "number": number(v), "by": who.by, "reason": who.reason, "at": now(), "sha256": sha256, "bytes": bytes, "image": image });
    std::fs::write(work.join(ABOUT), about.to_string()).map_err(bad)?;
    std::fs::rename(&apk, work.join(format!("{}-{}.apk", app.file(), name(v)))).map_err(bad)?;
    std::fs::rename(&work, folder.join(name(v))).map_err(bad)
}

/// An APK is a zip archive.
fn is_archive(path: &Path) -> bool {
    use std::io::Read as _;
    let mut start = [0_u8; 2];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut start))
        .is_ok_and(|()| start == *b"PK")
}

/// What `docker run` gets. The container may write into the folder of this one build and its two volumes, nowhere else.
fn args(t: &Tools, app: &App, v: Version, image: &str) -> Vec<String> {
    let s = &t.settings;
    let memory = format!("{}m", s.builder_memory);
    let volume = |what: &str| format!("{}-{KIND}-{what}:/{what}", s.project);
    let out = format!("{}/{}/.build:/out", s.installers_host, app.id);
    let mut a: Vec<String> = ["run", "--rm", "--pull", "never", "--name", &container(t)]
        .map(str::to_owned)
        .to_vec();
    a.extend(["--memory", &memory, "--memory-swap", &memory].map(str::to_owned));
    // When memory runs out all the same, the build goes first and the databases stay.
    a.extend(
        [
            "--oom-score-adj",
            "900",
            "--cpus",
            "2",
            "--cpu-shares",
            "128",
        ]
        .map(str::to_owned),
    );
    a.extend(["--pids-limit", "4096", "--cap-drop", "ALL"].map(str::to_owned));
    a.extend(["--security-opt", "no-new-privileges"].map(str::to_owned));
    for v in [out, volume("cache"), volume("keys")] {
        a.extend(["-v".to_owned(), v]);
    }
    // Only the shared phone app asks which app it is; the others know.
    let (kind, id) = match app.made {
        Made::Kind => (
            app.id,
            format!("cloud.dashapp.{}", app.id.replace('-', ".")),
        ),
        _ => ("", String::new()),
    };
    for (k, v) in [
        ("APP_DIR", app.project().to_owned()),
        ("APP_KIND", kind.to_owned()),
        ("APP_ID", id),
        ("APP_NAME", app.name.to_owned()),
        ("APP_VERSION", name(v)),
        ("APP_BUILD_NUMBER", number(v).to_string()),
        ("HEAP_MB", (s.builder_memory * 3 / 5).to_string()),
    ] {
        a.extend(["-e".to_owned(), format!("{k}={v}")]);
    }
    a.push(image.to_owned());
    a
}

/// Whether it worked, and everything it said.
async fn run(docker: &Docker, args: &[String]) -> Result<(bool, String), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = tokio::time::timeout(PATIENCE, docker.command(&args).output())
        .await
        .map_err(|_| "It took longer than an hour and was ended.".to_owned())?
        .map_err(|e| format!("Docker cannot be started: {e}"))?;
    let text = [out.stdout, out.stderr].concat();
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&text).into_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_grow_with_versions_and_memory_is_read() {
        assert!(number((1, 0, 10)) > number((1, 0, 9)));
        assert!(number((2, 0, 0)) > number((1, 999, 999)));
        assert!(
            number((999, 999, 999)) < 2_100_000_000,
            "Google Play's limit"
        );
        let text = "MemTotal: 16000000 kB\nMemAvailable:    2048000 kB\n";
        assert_eq!(free_memory(text), Some(2000));
        assert_eq!(free_memory("MemTotal: 1 kB"), None);
    }

    #[test]
    fn the_reason_is_what_gradle_says_went_wrong() {
        let log = "> Task :a\nFAILURE: Build failed.\n\n* What went wrong:\nNo space left on device\n\n* Try:\n> Run with --info\n";
        assert_eq!(reason(log), "No space left on device");
        assert_eq!(reason("one\ntwo\nthree\nfour"), "two three four");
    }
}
