//! One export job from start to end: read it from Marketing, fetch its media, run FFmpeg, keep the video in Uploads, and
//! tell Marketing how it goes (`rendering` with a percentage, then `done` with the file's address or `failed` with why).
//! A job that is already done, failed or cancelled is left alone, so hearing about it twice makes no second video.

use crate::plan::{self, Ask, Local};
use crate::platform::{Job, Platform};
use crate::timeline::Reel;
use futures::future::try_join_all;
use portal_engine::extension::BoxFuture;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;

/// What the renderer says of a job; Marketing's `update` reads the same fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub id: String,
    pub status: String,
    pub progress: i64,
    pub file_url: String,
    pub error: String,
}

impl Update {
    fn new(id: &str, status: &str, progress: i64) -> Self {
        Self {
            id: id.to_owned(),
            status: status.to_owned(),
            progress,
            file_url: String::new(),
            error: String::new(),
        }
    }
}

/// Where the updates go (the event bus, or a test).
pub trait Tell: Send + Sync {
    fn tell<'a>(&'a self, org: &'a str, u: Update) -> BoxFuture<'a, Result<(), String>>;
}

pub struct Renderer {
    pub platform: Platform,
    pub ffmpeg: String,
    pub ffprobe: String,
    pub font: String,
    /// Each job works in a folder of its own under this one, removed when it ends.
    pub work: PathBuf,
    pub threads: u32,
    /// The longest one video may take to make.
    pub limit: Duration,
}

/// How many media files are downloaded at once.
const AT_A_TIME: usize = 4;

/// Rendering takes the percentages from 10 to 95; fetching comes before and keeping after.
const FETCHED: i64 = 10;
const RENDERED: i64 = 95;

/// The name the video is kept under: the reel's name and version, without characters a file name cannot hold.
pub fn file_name(job: &Job) -> String {
    let clean: String = job
        .title
        .chars()
        .map(|c| {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = clean.chars().take(80).collect();
    let title = if title.is_empty() {
        "Reel".into()
    } else {
        title
    };
    let ext = if job.format == "webm" { "webm" } else { "mp4" };
    format!("{title} v{}.{ext}", job.version_number)
}

/// Reports `rendering` with a percentage: on the way only when it moved at least five points, a step always.
struct Meter<'a> {
    tell: &'a dyn Tell,
    org: &'a str,
    id: &'a str,
    told: i64,
}

impl Meter<'_> {
    async fn at(&mut self, percent: i64) -> Result<(), String> {
        if percent < self.told + 5 {
            return Ok(());
        }
        self.step(percent).await
    }

    async fn step(&mut self, percent: i64) -> Result<(), String> {
        self.told = percent;
        let u = Update::new(self.id, "rendering", percent);
        self.tell.tell(self.org, u).await
    }
}

impl Renderer {
    /// Works one job through. An error is only returned when Marketing could not be told.
    pub async fn handle(
        &self,
        org: &str,
        id: &str,
        actor: &str,
        tell: &dyn Tell,
    ) -> Result<(), String> {
        let job = match self.platform.job(org, id, actor).await {
            Ok(job) if job.status == "queued" || job.status == "rendering" => job,
            Ok(_) => return Ok(()),
            Err(e) => return self.fail(org, id, tell, e).await,
        };
        let mut meter = Meter {
            tell,
            org,
            id,
            told: 0,
        };
        meter.step(0).await?;
        let dir = self.work.join(uuid::Uuid::new_v4().simple().to_string());
        let made = match tokio::fs::create_dir_all(&dir).await {
            Ok(()) => self.make(org, actor, &job, &dir, &mut meter).await,
            Err(e) => Err(format!("The work folder could not be made: {e}")),
        };
        let _ = tokio::fs::remove_dir_all(&dir).await;
        match made {
            Ok(url) => {
                let mut u = Update::new(id, "done", 100);
                u.file_url = url;
                tell.tell(org, u).await
            }
            Err(e) => self.fail(org, id, tell, e).await,
        }
    }

    async fn fail(&self, org: &str, id: &str, tell: &dyn Tell, why: String) -> Result<(), String> {
        tracing::warn!(org, job = id, error = %why, "a reel could not be made");
        let mut u = Update::new(id, "failed", 0);
        u.error = why;
        tell.tell(org, u).await
    }

    async fn make(
        &self,
        org: &str,
        actor: &str,
        job: &Job,
        dir: &Path,
        meter: &mut Meter<'_>,
    ) -> Result<String, String> {
        let reel = Reel::parse(&job.timeline)?;
        // Each file once, whichever clips use it, several at a time: the waiting is most of the fetching.
        let mut wanted: Vec<(String, bool)> = Vec::new();
        for clip in reel.with_media() {
            let url = clip.url().unwrap_or_default().to_owned();
            if !wanted.iter().any(|(u, _)| *u == url) {
                wanted.push((url, clip.kind != "image"));
            }
        }
        let mut by_url: HashMap<&str, Local> = HashMap::new();
        for (n, group) in wanted.chunks(AT_A_TIME).enumerate() {
            let fetched = try_join_all(group.iter().enumerate().map(|(i, (url, sounds))| {
                let path = dir.join(format!("media-{}", n * AT_A_TIME + i));
                self.local(url, path, *sounds, actor)
            }))
            .await?;
            by_url.extend(group.iter().map(|(u, _)| u.as_str()).zip(fetched));
        }
        let media: HashMap<String, Local> = reel
            .with_media()
            .map(|c| (c.id.clone(), by_url[c.url().unwrap_or_default()].clone()))
            .collect();
        meter.step(FETCHED).await?;
        let out = dir.join(format!(
            "reel.{}",
            if job.format == "webm" { "webm" } else { "mp4" }
        ));
        let (dir_s, out_s) = (dir.to_string_lossy(), out.to_string_lossy());
        let ask = Ask {
            reel: &reel,
            aspect: &job.aspect,
            resolution: &job.resolution,
            format: &job.format,
            subtitles: job.subtitles,
            font: &self.font,
            media: &media,
            dir: &dir_s,
            out: &out_s,
            threads: self.threads,
        };
        let plan = plan::build(&ask)?;
        for (file, text) in &plan.texts {
            tokio::fs::write(file, text)
                .await
                .map_err(|e| format!("A text could not be written: {e}"))?;
        }
        self.run(&plan, meter).await?;
        meter.step(RENDERED).await?;
        self.platform.keep(org, actor, &file_name(job), &out).await
    }

    /// Downloads one media file and looks whether it has sound.
    async fn local(
        &self,
        url: &str,
        path: PathBuf,
        may_sound: bool,
        actor: &str,
    ) -> Result<Local, String> {
        self.platform.fetch(url, &path, actor).await?;
        let audio = may_sound && self.has_sound(&path).await;
        Ok(Local {
            path: path.to_string_lossy().into_owned(),
            audio,
        })
    }

    /// Whether a media file has a sound stream.
    pub async fn has_sound(&self, path: &Path) -> bool {
        let out = Command::new(&self.ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "a",
                "-show_entries",
                "stream=index",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .stdin(Stdio::null())
            .output()
            .await;
        out.is_ok_and(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
    }

    /// Runs FFmpeg, telling how far it is. Says why when it fails or takes longer than the limit.
    async fn run(&self, plan: &plan::Plan, meter: &mut Meter<'_>) -> Result<(), String> {
        let mut child = Command::new(&self.ffmpeg)
            .args(&plan.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("FFmpeg could not be started: {e}"))?;
        let mut errors = child.stderr.take().map(BufReader::new);
        let complaints = tokio::spawn(async move {
            let mut text = String::new();
            if let Some(e) = errors.as_mut() {
                let _ = e.read_to_string(&mut text).await;
            }
            text
        });
        let mut lines = child.stdout.take().map(|o| BufReader::new(o).lines());
        // The end is FFmpeg ending, not its output closing: another process may hold the pipe open for longer.
        let work = async {
            loop {
                tokio::select! {
                    line = next(&mut lines), if lines.is_some() => match line {
                        Some(line) => {
                            if let Some(p) = plan::progress(&line, plan.length_ms) {
                                meter.at(FETCHED + p * (RENDERED - FETCHED) / 100).await?;
                            }
                        }
                        None => lines = None,
                    },
                    status = child.wait() => return status.map_err(|e| e.to_string()),
                }
            }
        };
        let status = tokio::time::timeout(self.limit, work)
            .await
            .map_err(|_| "Making the video took too long.".to_owned())??;
        if status.success() {
            return Ok(());
        }
        let said = tokio::time::timeout(Duration::from_secs(5), complaints)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let last = said
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        Err(format!("FFmpeg could not make the video: {}", last.trim()))
    }
}

/// The next line FFmpeg writes; none when it has no more.
async fn next<R: tokio::io::AsyncBufRead + Unpin>(
    lines: &mut Option<tokio::io::Lines<R>>,
) -> Option<String> {
    match lines.as_mut() {
        Some(l) => l.next_line().await.ok().flatten(),
        None => None,
    }
}
