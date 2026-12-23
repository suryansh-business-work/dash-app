//! A reel's timeline: tracks of clips on a millisecond clock, text overlays, subtitle cues and the voiceover script.
//! It is kept as JSON on the reel, checked and tidied here whoever wrote it (the editor, AI, a tool), and changed by
//! small operations (`Op`) that AI proposes and a person accepts.

use portal_engine::mcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const ASPECTS: [&str; 4] = ["9:16", "1:1", "4:5", "16:9"];
/// The longest a reel can be: ten minutes.
pub const MAX_MS: i64 = 600_000;
const MAX_TRACKS: usize = 8;
const MAX_CLIPS: usize = 150;
const MAX_CUES: usize = 400;
const MAX_TEXT: usize = 500;
const MAX_NAME: usize = 120;
const MAX_SCRIPT: usize = 5000;
const KINDS: [&str; 3] = ["video", "audio", "text"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeline {
    pub version: u32,
    pub aspect: String,
    pub tracks: Vec<Track>,
    pub subtitles: Vec<Cue>,
    pub voice: Voice,
}

impl Default for Timeline {
    fn default() -> Self {
        Self::blank("9:16")
    }
}

/// `video` holds videos and pictures, `audio` music and voice, `text` the overlays.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: String,
    /// `video`, `image`, `audio` or `text`.
    pub kind: String,
    /// What it shows, for a clip that has no media yet.
    pub label: String,
    pub source: Option<Source>,
    /// Where it starts on the timeline, and how long it plays, in milliseconds.
    pub start: i64,
    pub duration: i64,
    /// Where in its media it starts playing.
    pub trim: i64,
    pub volume: f64,
    pub text: String,
    /// The middle of a text, in percent of the picture; its height in pixels of a 1080 wide picture.
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// `upload` (the library of Uploads), `stock` or `url`.
    pub kind: String,
    pub url: String,
    pub name: String,
    pub mime: String,
    pub thumb: String,
    /// How long the media is, when known.
    pub ms: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub script: String,
    pub language: String,
    /// The voice that read the script aloud, when one did.
    pub voice: String,
    /// Words a minute the script is read at; the cues follow it.
    pub wpm: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            script: String::new(),
            language: "en".into(),
            voice: String::new(),
            wpm: 150,
        }
    }
}

/// One change to a timeline, as AI proposes it: `add_clip`, `update_clip`, `remove_clip`, `set_aspect` or `set_script`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Op {
    /// add_clip, update_clip, remove_clip, set_aspect or set_script.
    pub op: String,
    /// The clip to change or remove.
    pub id: String,
    /// For add_clip: the id of a track, or its kind (video, audio or text).
    pub track: String,
    /// Words of a text clip; for add_clip of a clip without media, what it should show.
    pub text: Option<String>,
    pub label: Option<String>,
    pub start: Option<i64>,
    pub duration: Option<i64>,
    pub trim: Option<i64>,
    pub volume: Option<f64>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub size: Option<f64>,
    pub color: Option<String>,
    /// For set_aspect (9:16, 1:1, 4:5 or 16:9) and set_script: the new value.
    pub value: Option<String>,
}

/// What an operation did, in words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// `add`, `change` or `remove`.
    pub kind: &'static str,
    pub what: String,
}

fn secs(ms: i64) -> String {
    format!("{:.1}s", ms as f64 / 1000.0)
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

impl Timeline {
    pub fn blank(aspect: &str) -> Self {
        let track = |id: &str, kind: &str, name: &str| Track {
            id: id.into(),
            kind: kind.into(),
            name: name.into(),
            clips: Vec::new(),
        };
        Self {
            version: 1,
            aspect: aspect.into(),
            tracks: vec![
                track("t1", "video", "Video"),
                track("t2", "audio", "Audio"),
                track("t3", "text", "Text"),
            ],
            subtitles: Vec::new(),
            voice: Voice::default(),
        }
    }

    /// Reads the JSON a reel keeps; nothing at all is a blank timeline.
    pub fn parse(text: &str, aspect: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::blank(aspect));
        }
        serde_json::from_str(text).map_err(|_| "The timeline is not readable.".to_owned())
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Where the last clip or cue ends.
    pub fn duration(&self) -> i64 {
        let clips = self.tracks.iter().flat_map(|t| &t.clips);
        let ends = clips.map(|c| c.start + c.duration);
        ends.chain(self.subtitles.iter().map(|c| c.end))
            .max()
            .unwrap_or(0)
    }

    /// The clip with this id, on any track.
    #[cfg(test)]
    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.id == id)
    }

    pub fn clips(&self) -> impl Iterator<Item = (&Track, &Clip)> {
        self.tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(move |c| (t, c)))
    }

    fn next_id(&self, prefix: &str) -> String {
        let used = |id: &str| id.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
        let tracks = self.tracks.iter().map(|t| t.id.as_str());
        let clips = self.clips().map(|(_, c)| c.id.as_str());
        let top = tracks.chain(clips).filter_map(used).max().unwrap_or(0);
        format!("{prefix}{}", top + 1)
    }

    /// Checks everything and puts it right where it can be: unknown kinds, wrong sizes and ids are refused, numbers
    /// are kept inside their limits, text is cut. Gives back what is wrong, in words.
    pub fn tidy(&mut self) -> Result<(), Vec<String>> {
        let mut bad = Vec::new();
        if !ASPECTS.contains(&self.aspect.as_str()) {
            bad.push(format!("The shape is one of {}.", ASPECTS.join(", ")));
        }
        if self.tracks.len() > MAX_TRACKS {
            bad.push(format!("Use at most {MAX_TRACKS} tracks."));
        }
        if self.tracks.iter().map(|t| t.clips.len()).sum::<usize>() > MAX_CLIPS {
            bad.push(format!("Use at most {MAX_CLIPS} clips."));
        }
        if self.subtitles.len() > MAX_CUES {
            bad.push(format!("Use at most {MAX_CUES} subtitles."));
        }
        if !bad.is_empty() {
            return Err(bad);
        }
        self.version = 1;
        self.voice.script = self.voice.script.trim().chars().take(MAX_SCRIPT).collect();
        self.voice.wpm = self.voice.wpm.clamp(60, 260);
        if self.voice.language.trim().is_empty() {
            self.voice.language = "en".into();
        }
        let mut seen = std::collections::HashSet::new();
        let mut serial = 0u32;
        for t in &mut self.tracks {
            if !KINDS.contains(&t.kind.as_str()) {
                bad.push(format!(
                    "A track is video, audio or text, not \"{}\".",
                    t.kind
                ));
                continue;
            }
            t.name = t.name.trim().chars().take(MAX_NAME).collect();
            if t.id.trim().is_empty() || !seen.insert(format!("track:{}", t.id)) {
                serial += 1;
                t.id = format!("t{}", 1000 + serial);
                seen.insert(format!("track:{}", t.id));
            }
            for c in &mut t.clips {
                if let Err(why) = tidy_clip(c, &t.kind) {
                    bad.push(why);
                }
                if c.id.trim().is_empty() || !seen.insert(format!("clip:{}", c.id)) {
                    serial += 1;
                    c.id = format!("c{}", 1000 + serial);
                    seen.insert(format!("clip:{}", c.id));
                }
            }
            t.clips.sort_by_key(|c| (c.start, c.id.clone()));
        }
        for c in &mut self.subtitles {
            c.text = c.text.trim().chars().take(MAX_TEXT).collect();
            c.start = c.start.clamp(0, MAX_MS);
            c.end = c.end.clamp(c.start, MAX_MS);
        }
        self.subtitles.sort_by_key(|c| c.start);
        if self.duration() > MAX_MS {
            bad.push("A reel is at most ten minutes long.".into());
        }
        if bad.is_empty() { Ok(()) } else { Err(bad) }
    }

    /// Changes a copy with the operations, all or none: the first one that does not fit says why.
    pub fn apply(&self, ops: &[Op]) -> Result<(Self, Vec<Change>), String> {
        let mut now = self.clone();
        let mut said = Vec::new();
        for op in ops {
            said.push(now.one(op)?);
        }
        now.tidy().map_err(|bad| bad.join(" "))?;
        Ok((now, said))
    }

    fn track_at(&mut self, which: &str, kind: &str) -> Result<usize, String> {
        let pick = |s: &Self, key: &str| {
            s.tracks
                .iter()
                .position(|t| t.id == key)
                .or_else(|| s.tracks.iter().position(|t| t.kind == key))
        };
        if let Some(at) = pick(self, which) {
            return Ok(at);
        }
        if which.is_empty()
            && let Some(at) = self.tracks.iter().position(|t| t.kind == kind)
        {
            return Ok(at);
        }
        if self.tracks.len() >= MAX_TRACKS {
            return Err(format!("Use at most {MAX_TRACKS} tracks."));
        }
        let made = if KINDS.contains(&which) { which } else { kind };
        let id = self.next_id("t");
        self.tracks.push(Track {
            id,
            kind: made.into(),
            name: made[..1].to_uppercase() + &made[1..],
            clips: Vec::new(),
        });
        Ok(self.tracks.len() - 1)
    }

    fn one(&mut self, op: &Op) -> Result<Change, String> {
        match op.op.as_str() {
            "add_clip" => self.add(op),
            "update_clip" => self.update(op),
            "remove_clip" => {
                let said = self.describe(&op.id)?;
                for t in &mut self.tracks {
                    t.clips.retain(|c| c.id != op.id);
                }
                Ok(Change {
                    kind: "remove",
                    what: format!("Remove {said}"),
                })
            }
            "set_aspect" => {
                let to = op.value.clone().unwrap_or_default();
                if !ASPECTS.contains(&to.as_str()) {
                    return Err(format!("The shape is one of {}.", ASPECTS.join(", ")));
                }
                let what = format!("Change the shape from {} to {to}", self.aspect);
                self.aspect = to;
                Ok(Change {
                    kind: "change",
                    what,
                })
            }
            "set_script" => {
                let script = op.value.clone().unwrap_or_default();
                self.voice.script = script.trim().chars().take(MAX_SCRIPT).collect();
                self.subtitles = crate::reels::voice::cues(&self.voice.script, 0, self.voice.wpm);
                Ok(Change {
                    kind: "change",
                    what: "Write the voiceover again, with its subtitles".into(),
                })
            }
            other => Err(format!("\"{other}\" is not a change a timeline knows.")),
        }
    }

    fn describe(&self, id: &str) -> Result<String, String> {
        let (_, c) = self
            .clips()
            .find(|(_, c)| c.id == id)
            .ok_or_else(|| format!("There is no clip {id}."))?;
        let name = if c.kind == "text" {
            format!("\"{}\"", c.text)
        } else if !c.label.is_empty() {
            c.label.clone()
        } else {
            c.source
                .as_ref()
                .map_or_else(|| c.id.clone(), |s| s.name.clone())
        };
        Ok(format!("{} clip {name} at {}", c.kind, secs(c.start)))
    }

    fn add(&mut self, op: &Op) -> Result<Change, String> {
        let hint = if op.text.is_some() { "text" } else { "video" };
        let at = self.track_at(&op.track, hint)?;
        let kind = match self.tracks[at].kind.as_str() {
            "video" => "video",
            "audio" => "audio",
            _ => "text",
        };
        let id = self.next_id("c");
        let mut c = Clip {
            id,
            kind: kind.into(),
            start: op.start.unwrap_or_else(|| {
                self.tracks[at]
                    .clips
                    .iter()
                    .map(|c| c.start + c.duration)
                    .max()
                    .unwrap_or(0)
            }),
            duration: op.duration.unwrap_or(3000),
            ..Clip::default()
        };
        edit(&mut c, op);
        let said = format!(
            "Add {} clip at {} for {}",
            c.kind,
            secs(c.start),
            secs(c.duration)
        );
        let said = match (c.kind.as_str(), c.text.is_empty()) {
            ("text", false) => format!("{said}: \"{}\"", c.text),
            _ => said,
        };
        self.tracks[at].clips.push(c);
        Ok(Change {
            kind: "add",
            what: said,
        })
    }

    fn update(&mut self, op: &Op) -> Result<Change, String> {
        let said = self.describe(&op.id)?;
        for t in &mut self.tracks {
            if let Some(c) = t.clips.iter_mut().find(|c| c.id == op.id) {
                edit(c, op);
            }
        }
        let mut parts = Vec::new();
        if let Some(s) = op.start {
            parts.push(format!("start at {}", secs(s)));
        }
        if let Some(d) = op.duration {
            parts.push(format!("last {}", secs(d)));
        }
        if let Some(t) = &op.text {
            parts.push(format!("say \"{t}\""));
        }
        if op.trim.is_some() || op.volume.is_some() {
            parts.push("trim or volume".into());
        }
        if op.x.is_some() || op.y.is_some() || op.size.is_some() || op.color.is_some() {
            parts.push("look".into());
        }
        if parts.is_empty() {
            parts.push("stay as it is".into());
        }
        Ok(Change {
            kind: "change",
            what: format!("Make {said} {}", parts.join(", ")),
        })
    }
}

/// Puts what an operation says on a clip.
fn edit(c: &mut Clip, op: &Op) {
    if let Some(v) = &op.text {
        c.text.clone_from(v);
    }
    if let Some(v) = &op.label {
        c.label.clone_from(v);
    }
    if let Some(v) = &op.color {
        c.color.clone_from(v);
    }
    c.start = op.start.unwrap_or(c.start);
    c.duration = op.duration.unwrap_or(c.duration);
    c.trim = op.trim.unwrap_or(c.trim);
    c.volume = op.volume.unwrap_or(c.volume);
    c.x = op.x.unwrap_or(c.x);
    c.y = op.y.unwrap_or(c.y);
    c.size = op.size.unwrap_or(c.size);
}

fn tidy_clip(c: &mut Clip, track: &str) -> Result<(), String> {
    let allowed: &[&str] = match track {
        "video" => &["video", "image"],
        "audio" => &["audio"],
        _ => &["text"],
    };
    if c.kind.is_empty() {
        c.kind = allowed[0].into();
    }
    if !allowed.contains(&c.kind.as_str()) {
        return Err(format!(
            "A {track} track holds {} clips, not {}.",
            allowed.join(" or "),
            c.kind
        ));
    }
    c.start = c.start.clamp(0, MAX_MS);
    c.duration = c.duration.clamp(100, MAX_MS);
    c.trim = c.trim.clamp(0, MAX_MS);
    c.volume = if c.volume.is_finite() {
        c.volume.clamp(0.0, 1.0)
    } else {
        1.0
    };
    c.label = c.label.trim().chars().take(MAX_NAME).collect();
    c.text = c.text.trim().chars().take(MAX_TEXT).collect();
    if c.kind == "text" {
        c.source = None;
        c.x = if c.x.is_finite() {
            c.x.clamp(0.0, 100.0)
        } else {
            50.0
        };
        c.y = if c.y.is_finite() {
            c.y.clamp(0.0, 100.0)
        } else {
            80.0
        };
        c.size = if c.size.is_finite() && c.size > 0.0 {
            c.size.clamp(12.0, 200.0)
        } else {
            56.0
        };
        if !is_hex(&c.color) {
            c.color = "#ffffff".into();
        }
        return Ok(());
    }
    c.text.clear();
    if let Some(s) = &mut c.source {
        let ok =
            s.url.starts_with("https://") || (s.url.starts_with('/') && !s.url.starts_with("//"));
        if !ok {
            return Err("A source is an address that starts with https://.".into());
        }
        s.name = s.name.trim().chars().take(MAX_NAME).collect();
        s.ms = s.ms.clamp(0, MAX_MS * 10);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn video(start: i64, duration: i64, url: &str) -> Clip {
        Clip {
            kind: "video".into(),
            start,
            duration,
            volume: 1.0,
            source: Some(Source {
                kind: "url".into(),
                url: url.into(),
                ..Source::default()
            }),
            ..Clip::default()
        }
    }

    fn op(v: serde_json::Value) -> Op {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_timeline_is_read_tidied_and_measured() {
        assert_eq!(Timeline::parse(" ", "1:1").unwrap().aspect, "1:1");
        assert!(Timeline::parse("{", "1:1").is_err());
        let mut t = Timeline::blank("9:16");
        t.voice.script = format!("  {}  ", "w".repeat(6000));
        t.voice.wpm = 5;
        t.voice.language = " ".into();
        t.tracks[0].clips = vec![
            video(9000, 5000, "https://cdn.example/b.mp4"),
            video(0, 50, "https://cdn.example/a.mp4"),
            Clip {
                id: "c9".into(),
                ..video(0, 0, "https://cdn.example/c.mp4")
            },
            Clip {
                id: "c9".into(),
                kind: "image".into(),
                volume: f64::NAN,
                ..Clip::default()
            },
        ];
        t.tracks[2].clips = vec![Clip {
            kind: "text".into(),
            text: "  Hi ".into(),
            x: 400.0,
            y: f64::NAN,
            size: -1.0,
            color: "red".into(),
            source: Some(Source::default()),
            duration: 1000,
            ..Clip::default()
        }];
        t.subtitles = vec![
            Cue {
                start: 2000,
                end: 1000,
                text: " later ".into(),
            },
            Cue {
                start: -5,
                end: 900,
                text: "first".into(),
            },
        ];
        t.tidy().unwrap();
        assert_eq!(t.voice.script.chars().count(), MAX_SCRIPT);
        assert_eq!((t.voice.wpm, t.voice.language.as_str()), (60, "en"));
        let ids: Vec<&str> = t.tracks[0].clips.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids.len(), 4);
        assert!(ids.iter().all(|i| !i.is_empty()));
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), 4);
        assert!(t.tracks[0].clips.iter().all(|c| c.duration >= 100));
        assert_eq!(t.tracks[0].clips.last().unwrap().start, 9000);
        let text = &t.tracks[2].clips[0];
        assert_eq!(
            (text.x, text.y, text.size, text.color.as_str()),
            (100.0, 80.0, 56.0, "#ffffff")
        );
        assert!(text.source.is_none());
        assert_eq!(t.subtitles[0].text, "first");
        assert_eq!((t.subtitles[1].start, t.subtitles[1].end), (2000, 2000));
        assert_eq!(t.duration(), 14_000);
        assert_eq!(Timeline::parse(&t.json(), "9:16").unwrap(), t);
        assert!(t.clip("c9").is_some());
    }

    #[test]
    fn a_timeline_that_does_not_fit_says_why() {
        let mut t = Timeline::blank("2:3");
        assert!(t.tidy().unwrap_err()[0].contains("shape"));
        let mut t = Timeline::blank("9:16");
        t.tracks.extend((0..8).map(|_| Track::default()));
        t.subtitles = vec![Cue::default(); MAX_CUES + 1];
        t.tracks[0].clips = vec![Clip::default(); MAX_CLIPS + 1];
        assert_eq!(t.tidy().unwrap_err().len(), 3);
        let mut t = Timeline::blank("9:16");
        t.tracks[0].kind = "film".into();
        t.tracks[1].clips = vec![Clip {
            kind: "video".into(),
            ..Clip::default()
        }];
        t.tracks[2].clips = vec![Clip {
            kind: "audio".into(),
            ..Clip::default()
        }];
        t.tracks[0].clips = vec![Clip {
            source: Some(Source {
                url: "http://x/y".into(),
                ..Source::default()
            }),
            ..Clip::default()
        }];
        let bad = t.tidy().unwrap_err();
        assert!(bad[0].contains("film"));
        assert!(bad.iter().any(|b| b.contains("audio track holds audio")));
        assert!(bad.iter().any(|b| b.contains("text track holds text")));
        t.tracks.remove(0);
        t.tracks.remove(0);
        t.tracks.pop();
        t.tracks.push(Track {
            kind: "video".into(),
            clips: vec![
                video(0, 1, "//evil/x"),
                video(599_999, 999_999, "https://a/b"),
            ],
            ..Track::default()
        });
        let bad = t.tidy().unwrap_err();
        assert!(bad.iter().any(|b| b.contains("https://")));
        assert!(bad.iter().any(|b| b.contains("ten minutes")));
        let mut ok = Timeline::blank("9:16");
        ok.tracks[0].clips = vec![video(0, 2000, "/api/o/acme/files/f1")];
        ok.tracks[0].clips[0].source.as_mut().unwrap().ms = i64::MAX;
        ok.tidy().unwrap();
        assert_eq!(
            ok.tracks[0].clips[0].source.as_ref().unwrap().ms,
            MAX_MS * 10
        );
    }

    #[test]
    fn operations_change_a_copy_all_or_none() {
        let mut t = Timeline::blank("9:16");
        t.tracks[0].clips = vec![Clip {
            id: "c1".into(),
            label: "Door".into(),
            ..video(0, 3000, "https://cdn.example/a.mp4")
        }];
        t.tidy().unwrap();
        let ops = vec![
            op(
                json!({ "op": "add_clip", "track": "text", "text": "Hello", "start": 500, "duration": 1500 }),
            ),
            op(json!({ "op": "add_clip", "track": "audio", "duration": 2000 })),
            op(json!({ "op": "add_clip", "label": "Street", "duration": 1000 })),
            op(json!({ "op": "add_clip", "text": "", "track": "t3" })),
            op(
                json!({ "op": "update_clip", "id": "c1", "start": 100, "duration": 2500, "trim": 50, "volume": 0.5 }),
            ),
            op(json!({ "op": "update_clip", "id": "c1", "x": 10, "color": "#ff0000" })),
            op(json!({ "op": "update_clip", "id": "c1" })),
            op(json!({ "op": "update_clip", "id": "c1", "text": "x" })),
            op(json!({ "op": "set_aspect", "value": "1:1" })),
            op(json!({ "op": "set_script", "value": "Hello there. This is a reel." })),
            op(json!({ "op": "remove_clip", "id": "c1" })),
        ];
        let (after, said) = t.apply(&ops).unwrap();
        assert_eq!(t.aspect, "9:16");
        assert_eq!(after.aspect, "1:1");
        assert_eq!(said.len(), ops.len());
        assert_eq!(
            said[0],
            Change {
                kind: "add",
                what: "Add text clip at 0.5s for 1.5s: \"Hello\"".into()
            }
        );
        assert!(said[1].what.starts_with("Add audio clip at 0.0s"));
        assert!(
            said[4]
                .what
                .contains("start at 0.1s, last 2.5s, trim or volume")
        );
        assert!(said[5].what.contains("look"));
        assert!(said[6].what.contains("stay as it is"));
        assert_eq!(said[10].kind, "remove");
        assert!(after.clip("c1").is_none());
        assert!(!after.subtitles.is_empty());
        assert_eq!(after.voice.script, "Hello there. This is a reel.");
        assert_eq!(after.tracks[0].clips.len(), 1);
        let fresh = Timeline::blank("9:16");
        let (made, _) = fresh
            .apply(&[op(json!({ "op": "add_clip", "track": "overlay" }))])
            .unwrap();
        assert_eq!(made.tracks.len(), 4);
        assert_eq!(made.tracks[3].kind, "video");
        for (bad, why) in [
            (json!({ "op": "fly" }), "not a change"),
            (json!({ "op": "update_clip", "id": "nope" }), "no clip nope"),
            (json!({ "op": "remove_clip", "id": "nope" }), "no clip nope"),
            (json!({ "op": "set_aspect", "value": "3:2" }), "shape"),
            (
                json!({ "op": "add_clip", "duration": 99_999_999 }),
                "ten minutes",
            ),
        ] {
            assert!(t.apply(&[op(bad)]).unwrap_err().contains(why), "{why}");
        }
        let full = Timeline {
            tracks: (0..MAX_TRACKS)
                .map(|i| Track {
                    id: format!("t{i}"),
                    kind: "audio".into(),
                    ..Track::default()
                })
                .collect(),
            ..Timeline::blank("9:16")
        };
        assert!(
            full.apply(&[op(json!({ "op": "add_clip", "track": "video" }))])
                .unwrap_err()
                .contains("tracks")
        );
    }

    #[test]
    fn what_a_clip_is_called_in_a_change() {
        let mut t = Timeline::blank("9:16");
        t.tracks[0].clips = vec![
            Clip {
                id: "c1".into(),
                source: Some(Source {
                    name: "beach.mp4".into(),
                    url: "https://a/b".into(),
                    ..Source::default()
                }),
                ..video(0, 1000, "https://a/b")
            },
            Clip {
                id: "c2".into(),
                kind: "video".into(),
                ..Clip::default()
            },
        ];
        assert!(t.describe("c1").unwrap().contains("beach.mp4"));
        assert!(t.describe("c2").unwrap().contains("c2"));
    }
}
