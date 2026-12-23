//! Export jobs: a reel asked to be made into a video file. The job keeps the timeline as it was when it was asked for,
//! so the reel can go on changing, and tells every portal (`marketing.reel-exports.created`, without the timeline).
//! The reel renderer (`core/platform/workers/reel-render`) hears that, reads the job with its timeline through the
//! internal route ([`for_renderer`]), makes the video with FFmpeg, keeps it in Uploads and reports back with
//! `reel-render.exports.updated` ([`rendered`]). A person or tool may report through `update` too
//! (`marketing.reel-exports.updated` tells the rest); until somebody does, a job stays queued.

use super::checks;
use super::{Export, Reel, version_of};
use crate::common::{conflict, fields, refuse, tell};
use crate::store::{self, Row};
use crate::util::{instant, now_ms, text};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

const OPEN: [&str; 2] = ["queued", "rendering"];
pub const CREATED: &str = "marketing.reel-exports.created";
pub const UPDATED: &str = "marketing.reel-exports.updated";
/// What the reel renderer reports of a job.
pub const RENDERED: &str = "reel-render.exports.updated";
const RENDERER: &str = "reel-render";

pub fn row(r: &Row<Export>) -> Value {
    let mut v = r.json();
    // The snapshot is for the renderer; a list does not need it.
    v["timeline"] = Value::Null;
    v
}

/// What other portals hear of a job.
async fn told(
    records: &Records,
    org: &str,
    kind: &str,
    title: &str,
    r: &Row<Export>,
    by: &str,
) -> ApiResult<()> {
    // The renderer reads the timeline from the job: the bus and the logs do not need it.
    let values = row(r);
    let data =
        json!({ "id": r.id, "title": title, "values": values, "changed": [], "source": null });
    tell(records, org, kind, by, data).await
}

/// Asks for a video file of a reel. A reel with errors in its check is not exported; asking again for what is
/// already waiting gives the job that waits.
pub async fn ask(
    records: &Records,
    org: &str,
    reel: &Reel,
    format: &str,
    resolution: &str,
    subtitles: bool,
    by: &str,
) -> ApiResult<Value> {
    let v = &reel.rec.values;
    let report = checks::run(
        &reel.timeline,
        &text(v, "platform").unwrap_or_default(),
        &text(v, "caption").unwrap_or_default(),
    );
    if let Some(first) = report.issues.iter().find(|i| i.level == "error") {
        let more = report.errors - 1;
        let tail = if more == 0 {
            String::new()
        } else {
            format!(" (and {more} more)")
        };
        return Err(refuse(format!(
            "Fix this before exporting: {}{tail}",
            first.message
        )));
    }
    let number = version_of(&reel.rec);
    let mine = doc! { "data.reel": &reel.rec.id, "data.status": { "$in": OPEN.to_vec() }, "data.format": format, "data.resolution": resolution, "data.versionNumber": number, "data.subtitles": subtitles };
    if let Some(waiting) = store::find::<Export>(records, org, mine).await?.first() {
        return Ok(row(waiting));
    }
    let data = Export {
        reel: reel.rec.id.clone(),
        format: format.to_owned(),
        resolution: resolution.to_owned(),
        status: "queued".into(),
        progress: 0,
        file_url: String::new(),
        error: String::new(),
        version_number: number,
        duration_ms: reel.timeline.duration(),
        aspect: reel.timeline.aspect.clone(),
        timeline: reel.timeline.json(),
        finished_at: String::new(),
        subtitles,
    };
    let made = store::add(records, org, data, by).await?;
    let title = text(v, "name").unwrap_or_default();
    told(records, org, CREATED, &title, &made, by).await?;
    Ok(row(&made))
}

/// The jobs of a reel, newest first.
pub async fn list(records: &Records, org: &str, reel: &str) -> ApiResult<Vec<Value>> {
    let all = store::find::<Export>(records, org, doc! { "data.reel": reel }).await?;
    Ok(all.iter().take(20).map(row).collect())
}

/// What a renderer says of a job.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Progress {
    /// rendering, done, failed or cancelled.
    pub status: String,
    /// Where the finished file is: an https address.
    #[serde(alias = "fileUrl")]
    pub file_url: String,
    pub error: String,
    /// How far it is, 0 to 100.
    pub progress: i64,
}

/// Reports on a job: it moves from queued to rendering to done, failed or cancelled, never back.
pub async fn update(
    records: &Records,
    org: &str,
    id: &str,
    p: &Progress,
    by: &str,
) -> ApiResult<Value> {
    let job = store::get::<Export>(records, org, id).await?;
    let was = job.data.status.clone();
    let allowed: &[&str] = match was.as_str() {
        "queued" => &["rendering", "failed", "cancelled"],
        "rendering" => &["rendering", "done", "failed", "cancelled"],
        _ => &[],
    };
    if !allowed.contains(&p.status.as_str()) {
        return Err(conflict(format!(
            "A job that is {was} cannot become {}.",
            p.status
        )));
    }
    if p.status == "done" && !p.file_url.starts_with("https://") {
        return Err(fields(&[(
            "fileUrl",
            "Give the address of the finished file, starting with https://",
        )]));
    }
    let why: String = p.error.trim().chars().take(500).collect();
    let saved = store::change::<Export>(records, org, id, |e| {
        e.status.clone_from(&p.status);
        e.progress = p.progress.clamp(0, 100);
        match p.status.as_str() {
            "done" => {
                e.progress = 100;
                e.file_url.clone_from(&p.file_url);
                e.error.clear();
            }
            "failed" => {
                e.error = if why.is_empty() {
                    "The video could not be made.".into()
                } else {
                    why.clone()
                }
            }
            _ => {}
        }
        if matches!(p.status.as_str(), "done" | "failed" | "cancelled") {
            e.finished_at = instant(now_ms());
        }
    })
    .await?;
    if p.status == "done"
        && let Ok(r) = super::load(records, org, &saved.data.reel).await
        && text(&r.rec.values, "status").as_deref() != Some("archived")
    {
        let set = serde_json::Map::from_iter([("status".to_owned(), json!("exported"))]);
        crate::common::save(records, org, super::REELS, &r.rec, set, by).await?;
    }
    let title = text(
        &crate::common::live(records, org, super::REELS, &saved.data.reel)
            .await?
            .values,
        "name",
    )
    .unwrap_or_default();
    told(records, org, UPDATED, &title, &saved, by).await?;
    Ok(row(&saved))
}

/// The job as the renderer needs it: with the timeline it was asked with, and the reel's name.
pub async fn for_renderer(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let job = store::get::<Export>(records, org, id).await?;
    let reel = crate::common::live(records, org, super::REELS, &job.data.reel).await;
    let mut v = job.json();
    v["title"] = json!(
        reel.ok()
            .and_then(|r| text(&r.values, "name"))
            .unwrap_or_default()
    );
    Ok(v)
}

/// Applies what the reel renderer reports. A report that no longer fits its job (cancelled meanwhile, or gone) is only
/// noted: the renderer can do nothing about it, and the event must not wait in the dead-letter queue.
pub async fn rendered(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let p: Progress = serde_json::from_value(ev.data.clone()).unwrap_or_default();
    match update(records, &ev.org_id, id, &p, RENDERER).await {
        Err(e) if e.status.is_client_error() => {
            tracing::warn!(org = %ev.org_id, job = id, error = %e.message, "a renderer's report does not fit its job");
            Ok(())
        }
        other => other.map(|_| ()),
    }
}
