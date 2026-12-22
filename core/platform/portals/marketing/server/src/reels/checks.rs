//! The check before a reel is exported or posted: how long it is, its shape, media that is missing, subtitles that do
//! not fit, and what the network it is for takes. Nothing is saved; it is worked out from the reel each time.

use super::timeline::Timeline;
use super::voice::CUE_CHARS;
use crate::planner;
use serde::Serialize;

/// What a network takes of a reel: the longest it may be and the shapes it shows well. A network that is not here
/// takes any.
struct Limit {
    id: &'static str,
    most_ms: i64,
    shapes: &'static [&'static str],
}

const LIMITS: [Limit; 6] = [
    Limit {
        id: "instagram",
        most_ms: 180_000,
        shapes: &["9:16"],
    },
    Limit {
        id: "facebook",
        most_ms: 90_000,
        shapes: &["9:16"],
    },
    Limit {
        id: "youtube",
        most_ms: 180_000,
        shapes: &["9:16"],
    },
    Limit {
        id: "threads",
        most_ms: 300_000,
        shapes: &[],
    },
    Limit {
        id: "linkedin",
        most_ms: 600_000,
        shapes: &[],
    },
    Limit {
        id: "x",
        most_ms: 140_000,
        shapes: &[],
    },
];
/// Shorter than this is a still picture, not a reel.
const SHORTEST_MS: i64 = 3000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    /// `error` stops the export; `warning` only says.
    pub level: &'static str,
    pub code: &'static str,
    pub message: String,
    /// The clip it is about.
    pub clip: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub ok: bool,
    pub errors: usize,
    pub warnings: usize,
    pub duration_ms: i64,
    pub platform: String,
    pub issues: Vec<Issue>,
}

fn issue(
    level: &'static str,
    code: &'static str,
    message: impl Into<String>,
    clip: Option<&str>,
) -> Issue {
    Issue {
        level,
        code,
        message: message.into(),
        clip: clip.map(str::to_owned),
    }
}

pub fn run(t: &Timeline, platform: &str, caption: &str) -> Report {
    let mut out = Vec::new();
    let duration = t.duration();
    let network = planner::rule(platform);
    let limit = LIMITS.iter().find(|l| l.id == platform);
    let name = network.map_or(platform, |n| n.name);
    if duration == 0 {
        out.push(issue(
            "error",
            "empty",
            "The reel is empty: add a clip.",
            None,
        ));
    } else if duration < SHORTEST_MS {
        out.push(issue(
            "warning",
            "short",
            "The reel is under 3 seconds.",
            None,
        ));
    }
    if let Some(l) = limit {
        if duration > l.most_ms {
            let max = l.most_ms / 1000;
            out.push(issue(
                "error",
                "too-long",
                format!(
                    "{name} takes reels of up to {max} seconds; this one is {}.",
                    duration / 1000
                ),
                None,
            ));
        }
        if !l.shapes.is_empty() && !l.shapes.contains(&t.aspect.as_str()) {
            out.push(issue(
                "warning",
                "shape",
                format!(
                    "{name} shows reels best as {}; this one is {}.",
                    l.shapes.join(" or "),
                    t.aspect
                ),
                None,
            ));
        }
    }
    if network.is_some_and(|n| !n.formats.contains(&"reel")) {
        out.push(issue(
            "error",
            "no-reels",
            format!("{name} has no reels here."),
            None,
        ));
    }
    let visual = t
        .clips()
        .filter(|(_, c)| c.kind != "text" && c.kind != "audio")
        .count();
    if duration > 0 && visual == 0 {
        out.push(issue(
            "warning",
            "no-picture",
            "No picture or video is on the timeline; only text is.",
            None,
        ));
    }
    for (track, c) in t.clips() {
        let what = if c.label.is_empty() {
            c.id.clone()
        } else {
            c.label.clone()
        };
        if c.kind == "text" {
            if c.text.trim().is_empty() {
                out.push(issue(
                    "warning",
                    "empty-text",
                    "A text overlay has no words.",
                    Some(&c.id),
                ));
            }
        } else if c.source.is_none() {
            out.push(issue(
                "error",
                "missing-media",
                format!("{what} on the {} track has no media yet.", track.kind),
                Some(&c.id),
            ));
        } else if let Some(s) = c.source.as_ref().filter(|s| s.ms > 0 && c.kind != "image")
            && c.trim + c.duration > s.ms
        {
            out.push(issue(
                "warning",
                "past-media",
                format!(
                    "{what} plays longer than its media, which is {} seconds.",
                    s.ms / 1000
                ),
                Some(&c.id),
            ));
        }
    }
    for track in t.tracks.iter().filter(|t| t.kind == "video") {
        for pair in track.clips.windows(2) {
            if pair[0].start + pair[0].duration > pair[1].start {
                out.push(issue(
                    "warning",
                    "overlap",
                    format!(
                        "Two clips of the {} track play at the same time.",
                        track.name
                    ),
                    Some(&pair[1].id),
                ));
            }
        }
    }
    if t.voice.script.is_empty() && t.subtitles.is_empty() {
        out.push(issue(
            "warning",
            "no-subtitles",
            "There are no subtitles: most people watch without sound.",
            None,
        ));
    }
    for (i, c) in t.subtitles.iter().enumerate() {
        if c.text.chars().count() > CUE_CHARS {
            out.push(issue(
                "warning",
                "long-subtitle",
                format!("Subtitle {} is longer than {CUE_CHARS} characters.", i + 1),
                None,
            ));
        }
        if c.end > duration || t.subtitles.get(i + 1).is_some_and(|n| n.start < c.end) {
            out.push(issue(
                "warning",
                "subtitle-time",
                format!(
                    "Subtitle {} overlaps the next or runs past the reel.",
                    i + 1
                ),
                None,
            ));
        }
    }
    let written = caption.trim().chars().count();
    if written == 0 {
        out.push(issue(
            "warning",
            "no-caption",
            "The post has no caption yet.",
            None,
        ));
    } else if let Some(n) = network.filter(|n| written > n.max) {
        out.push(issue(
            "error",
            "caption",
            format!(
                "The caption is {written} characters; {name} takes {}.",
                n.max
            ),
            None,
        ));
    }
    let errors = out.iter().filter(|i| i.level == "error").count();
    Report {
        ok: errors == 0,
        errors,
        warnings: out.len() - errors,
        duration_ms: duration,
        platform: platform.to_owned(),
        issues: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reels::timeline::{Clip, Cue, Source};

    fn clip(kind: &str, start: i64, duration: i64, url: Option<&str>) -> Clip {
        Clip {
            id: format!("c{start}"),
            kind: kind.into(),
            start,
            duration,
            source: url.map(|u| Source {
                url: u.into(),
                ms: 5000,
                ..Source::default()
            }),
            ..Clip::default()
        }
    }

    fn codes(r: &Report) -> Vec<&'static str> {
        r.issues.iter().map(|i| i.code).collect()
    }

    #[test]
    fn an_empty_reel_has_nothing_to_post() {
        let r = run(&Timeline::blank("9:16"), "instagram", "");
        assert!(!r.ok);
        assert_eq!(codes(&r), ["empty", "no-subtitles", "no-caption"]);
        assert_eq!((r.errors, r.warnings), (1, 2));
    }

    #[test]
    fn a_reel_is_held_to_its_network() {
        let mut t = Timeline::blank("1:1");
        t.tracks[0].clips = vec![
            clip("video", 0, 2000, Some("https://a/b.mp4")),
            clip("video", 1000, 100_000, None),
            clip("image", 200_000, 1000, Some("https://a/b.jpg")),
        ];
        t.tracks[2].clips = vec![Clip {
            text: " ".into(),
            ..clip("text", 0, 1000, None)
        }];
        t.tracks[1].clips = vec![clip("audio", 0, 9000, Some("https://a/b.mp3"))];
        t.subtitles = vec![
            Cue {
                start: 0,
                end: 5000,
                text: "x".repeat(90),
            },
            Cue {
                start: 4000,
                end: 500_000,
                text: "ok".into(),
            },
        ];
        let r = run(&t, "facebook", &"c".repeat(70_000));
        let got = codes(&r);
        for want in [
            "too-long",
            "shape",
            "missing-media",
            "empty-text",
            "overlap",
            "past-media",
            "long-subtitle",
            "subtitle-time",
            "caption",
        ] {
            assert!(got.contains(&want), "{want} in {got:?}");
        }
        assert!(!r.ok);
        assert_eq!(r.duration_ms, 500_000);
        assert_eq!(
            r.issues
                .iter()
                .find(|i| i.code == "missing-media")
                .unwrap()
                .clip
                .as_deref(),
            Some("c1000")
        );
        let r = run(&t, "nowhere", "short");
        assert!(!codes(&r).contains(&"too-long") && !codes(&r).contains(&"caption"));
        let r = run(&t, "threads", "hi");
        assert!(codes(&r).contains(&"no-reels"));
    }

    #[test]
    fn a_good_reel_passes() {
        let mut t = Timeline::blank("9:16");
        t.tracks[0].clips = vec![clip("video", 0, 4000, Some("https://a/b.mp4"))];
        t.subtitles = vec![Cue {
            start: 0,
            end: 3000,
            text: "Hi".into(),
        }];
        let r = run(&t, "instagram", "A caption");
        assert!(r.ok && r.issues.is_empty());
        t.tracks[0].clips = vec![];
        t.subtitles[0].end = 2000;
        t.tracks[2].clips = vec![Clip {
            text: "Only words".into(),
            ..clip("text", 0, 1000, None)
        }];
        let r = run(&t, "instagram", "A caption");
        assert_eq!(codes(&r), ["short", "no-picture"]);
    }
}
