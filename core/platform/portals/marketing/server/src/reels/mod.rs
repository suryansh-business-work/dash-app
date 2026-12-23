//! The reel studio: reels with a timeline of clips, text and subtitles, the versions and variants of each, media to
//! make them from, AI that creates and edits them, a check before posting, results, and export jobs.
//!
//! A reel is a `reels` record; its timeline is JSON on it (`timeline`). Every saved change of the timeline leaves a
//! version behind (`_reel_versions`), and a variant is a copy that goes its own way. An export is a job
//! (`_reel_exports`) that holds the timeline as it was asked for; `marketing.reel-exports.created` tells whoever
//! renders it.

mod ai;
mod api;
pub mod checks;
mod exports;
mod library;
pub mod made;
mod results;
#[cfg(test)]
mod tests;
pub mod timeline;
pub mod voice;

pub use ai::prompts;
pub use api::{router, tools};
pub use library::LIBRARY;

/// The events the reel studio hears: Uploads' files, and the reel renderer's reports.
pub fn bindings() -> Vec<String> {
    let mut keys = library::bindings().to_vec();
    keys.push(exports::RENDERED.to_owned());
    keys
}

/// Handles an event of the reel studio; false when it is not one.
pub async fn on_event(records: &Records, ev: &portal_engine::events::Envelope) -> ApiResult<bool> {
    if ev.kind == exports::RENDERED {
        exports::rendered(records, ev).await?;
        return Ok(true);
    }
    library::on_event(records, ev).await
}

use crate::common::{conflict, fields, live, refuse, save};
use crate::store::{self, Kept};
use crate::util::{int, text};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::records::{Actor, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use timeline::Timeline;

pub const REELS: &str = "reels";
/// How many versions of a reel are kept.
const KEEP: usize = 50;
const NAME: usize = 80;

/// A saved state of a reel's timeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub reel: String,
    pub number: i64,
    /// `save`, `ai-create`, `chat-edit`, `voice`, `restore` or `duplicate`.
    pub origin: String,
    pub note: String,
    pub timeline: String,
    pub duration_ms: i64,
}

impl Kept for Version {
    const COLL: &'static str = "_reel_versions";
    const GONE: &'static str = "That version is not there any more.";
}

/// A request for a video file of a reel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    pub reel: String,
    pub format: String,
    pub resolution: String,
    /// `queued`, `rendering`, `done`, `failed` or `cancelled`.
    pub status: String,
    pub progress: i64,
    pub file_url: String,
    pub error: String,
    pub version_number: i64,
    pub duration_ms: i64,
    pub aspect: String,
    /// The timeline as it was when the export was asked for.
    pub timeline: String,
    pub finished_at: String,
    /// Whether the subtitle cues are burnt into the picture. Jobs from before it was asked had them.
    #[serde(default = "yes")]
    pub subtitles: bool,
}

fn yes() -> bool {
    true
}

impl Kept for Export {
    const COLL: &'static str = "_reel_exports";
    const GONE: &'static str = "That export is not there any more.";
}

pub fn indexes() -> [(&'static str, Vec<mongodb::bson::Document>); 3] {
    let by_reel = vec![doc! { "orgId": 1, "data.reel": 1, "at": -1 }];
    [
        (Version::COLL, by_reel.clone()),
        (Export::COLL, by_reel),
        (
            LIBRARY,
            vec![
                doc! { "orgId": 1, "at": -1 },
                doc! { "orgId": 1, "mime": 1 },
            ],
        ),
    ]
}

/// What every way of saving a reel keeps to: a timeline that fits, and the figures read from it.
pub fn check_write(d: &mut Draft) -> ApiResult<()> {
    if d.module != REELS || !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let shape = d.text("aspect").to_owned();
    let shape = if shape.is_empty() {
        "9:16".into()
    } else {
        shape
    };
    let mut t =
        Timeline::parse(d.text("timeline"), &shape).map_err(|e| fields(&[("timeline", e)]))?;
    if timeline::ASPECTS.contains(&shape.as_str()) {
        t.aspect = shape;
    }
    t.tidy()
        .map_err(|bad| fields(&[("timeline", bad.join(" "))]))?;
    d.values.insert("aspect".into(), json!(t.aspect));
    d.values.insert("durationMs".into(), json!(t.duration()));
    d.values.insert("timeline".into(), json!(t.json()));
    Ok(())
}

/// A reel, with its timeline read.
pub struct Reel {
    pub rec: RecordView,
    pub timeline: Timeline,
}

pub async fn load(records: &Records, org: &str, id: &str) -> ApiResult<Reel> {
    let rec = live(records, org, REELS, id).await?;
    let aspect = text(&rec.values, "aspect").unwrap_or_else(|| "9:16".into());
    let timeline = Timeline::parse(&text(&rec.values, "timeline").unwrap_or_default(), &aspect)
        .map_err(refuse)?;
    Ok(Reel { rec, timeline })
}

/// A text, or nothing when it is empty.
pub fn some(s: &str) -> Value {
    if s.is_empty() { Value::Null } else { json!(s) }
}

pub fn version_of(r: &RecordView) -> i64 {
    int(&r.values, "revision").unwrap_or(0)
}

/// What somebody may say when they begin a reel.
pub struct Begin<'a> {
    pub name: &'a str,
    pub aspect: &'a str,
    pub platform: &'a str,
    pub caption: &'a str,
    /// How the first version came to be, and what to say of it.
    pub origin: &'a str,
    pub note: &'a str,
}

fn name_of(raw: &str) -> ApiResult<String> {
    let name: String = raw.trim().chars().take(NAME + 1).collect();
    if name.is_empty() || name.chars().count() > NAME {
        return Err(fields(&[("name", "Give it a name of up to 80 characters")]));
    }
    Ok(name)
}

pub fn platform_ok(p: &str) -> ApiResult<()> {
    if p.is_empty() || crate::planner::rule(p).is_some() {
        Ok(())
    } else {
        Err(fields(&[("platform", "Pick one of the networks")]))
    }
}

/// Makes a reel with this timeline, and its first version.
pub async fn begin(
    records: &Records,
    org: &str,
    b: &Begin<'_>,
    mut t: Timeline,
    extra: Map<String, Value>,
    by: &str,
) -> ApiResult<Reel> {
    let name = name_of(b.name)?;
    platform_ok(b.platform)?;
    if !timeline::ASPECTS.contains(&b.aspect) {
        return Err(fields(&[("aspect", "Pick a shape")]));
    }
    t.aspect = b.aspect.to_owned();
    let caption: String = b.caption.trim().chars().take(5000).collect();
    let mut v = Map::new();
    v.insert("name".into(), json!(name));
    v.insert("status".into(), json!("draft"));
    v.insert("aspect".into(), json!(b.aspect));
    v.insert("platform".into(), some(b.platform));
    v.insert("caption".into(), json!(caption));
    v.insert("timeline".into(), json!(t.json()));
    v.insert("revision".into(), json!(1));
    v.extend(extra);
    let rec = records
        .create(org, REELS, &v, None, &Actor::person(by))
        .await?;
    let reel = load(records, org, &rec.id).await?;
    snapshot(
        records,
        org,
        &reel.rec,
        &reel.timeline,
        b.origin,
        b.note,
        by,
    )
    .await?;
    Ok(reel)
}

/// Keeps the timeline as it is now as a version of the reel, and forgets the oldest past the fifty kept.
async fn snapshot(
    records: &Records,
    org: &str,
    reel: &RecordView,
    t: &Timeline,
    origin: &str,
    note: &str,
    by: &str,
) -> ApiResult<()> {
    let data = Version {
        reel: reel.id.clone(),
        number: version_of(reel),
        origin: origin.to_owned(),
        note: note.trim().chars().take(300).collect(),
        timeline: t.json(),
        duration_ms: t.duration(),
    };
    store::add(records, org, data, by).await?;
    let all = store::find::<Version>(records, org, doc! { "data.reel": &reel.id }).await?;
    let old: Vec<&str> = all.iter().skip(KEEP).map(|v| v.id.as_str()).collect();
    if !old.is_empty() {
        store::remove(records, org, Version::COLL, doc! { "_id": { "$in": old } }).await?;
    }
    Ok(())
}

/// Why and by whom a timeline is saved. `rev` is the version the person worked from.
pub struct Saved<'a> {
    pub rev: Option<i64>,
    pub origin: &'a str,
    pub note: &'a str,
    pub by: &'a str,
}

/// Saves a new timeline for a reel and keeps it as a version.
pub async fn save_timeline(
    records: &Records,
    org: &str,
    reel: &Reel,
    mut t: Timeline,
    s: &Saved<'_>,
) -> ApiResult<Reel> {
    let Saved {
        rev,
        origin,
        note,
        by,
    } = *s;
    if rev.is_some_and(|r| r != version_of(&reel.rec)) {
        return Err(conflict(
            "This reel was changed in the meantime. Reload it and try again.",
        ));
    }
    t.tidy()
        .map_err(|bad| fields(&[("timeline", bad.join(" "))]))?;
    let set = Map::from_iter([
        ("timeline".to_owned(), json!(t.json())),
        ("aspect".to_owned(), json!(t.aspect)),
        ("durationMs".to_owned(), json!(t.duration())),
        ("revision".to_owned(), json!(version_of(&reel.rec) + 1)),
    ]);
    let rec = save(records, org, REELS, &reel.rec, set, by).await?;
    snapshot(records, org, &rec, &t, origin, note, by).await?;
    load(records, org, &rec.id).await
}

/// The versions of a reel, newest first, without their timelines.
pub async fn versions(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Value>> {
    let all = store::find::<Version>(records, org, doc! { "data.reel": id }).await?;
    Ok(all
        .iter()
        .map(|v| {
            json!({
                "id": v.id, "number": v.data.number, "origin": v.data.origin, "note": v.data.note,
                "durationMs": v.data.duration_ms, "at": crate::util::instant(v.at), "by": v.by,
            })
        })
        .collect())
}

/// Puts an older version back as a new one: the history only grows.
pub async fn restore(
    records: &Records,
    org: &str,
    reel: &Reel,
    version_id: &str,
    by: &str,
) -> ApiResult<Reel> {
    let v = store::get::<Version>(records, org, version_id).await?;
    if v.data.reel != reel.rec.id {
        return Err(refuse("That version belongs to another reel."));
    }
    let t = Timeline::parse(&v.data.timeline, &reel.timeline.aspect).map_err(refuse)?;
    let note = format!("Back to version {}", v.data.number);
    let s = Saved {
        rev: None,
        origin: "restore",
        note: &note,
        by,
    };
    save_timeline(records, org, reel, t, &s).await
}

/// A copy of a reel that goes its own way, with its own versions.
pub async fn variant(
    records: &Records,
    org: &str,
    from: &Reel,
    label: &str,
    aspect: Option<&str>,
    platform: Option<&str>,
    by: &str,
) -> ApiResult<Reel> {
    let label: String = label.trim().chars().take(60).collect();
    let was = text(&from.rec.values, "name").unwrap_or_default();
    let name = if label.is_empty() {
        format!("{was} (variant)")
    } else {
        format!("{was} ({label})")
    };
    let name: String = name.chars().take(NAME).collect();
    let plat = platform
        .map(str::to_owned)
        .or_else(|| text(&from.rec.values, "platform"))
        .unwrap_or_default();
    let mut extra = Map::new();
    extra.insert("variantOf".into(), json!(from.rec.id));
    extra.insert("variantLabel".into(), some(&label));
    let caption = text(&from.rec.values, "caption").unwrap_or_default();
    let note = format!("A variant of {was}");
    let b = Begin {
        name: &name,
        aspect: aspect.unwrap_or(&from.timeline.aspect),
        platform: &plat,
        caption: &caption,
        origin: "duplicate",
        note: &note,
    };
    begin(records, org, &b, from.timeline.clone(), extra, by).await
}

/// The reels that were made from this one.
pub async fn variants(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Value>> {
    let mine = Map::from_iter([("variantOf".to_owned(), json!(id))]);
    Ok(records
        .all(org, REELS, &mine)
        .await?
        .iter()
        .map(|r| {
            json!({
                "id": r.id, "name": r.values.get("name"), "aspect": r.values.get("aspect"),
                "platform": r.values.get("platform"), "status": r.values.get("status"), "variantLabel": r.values.get("variantLabel"),
            })
        })
        .collect())
}
