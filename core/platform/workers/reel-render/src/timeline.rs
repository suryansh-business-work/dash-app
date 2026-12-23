//! What the renderer reads of a reel's timeline, as Marketing keeps it (JSON on the export job). Marketing has already
//! checked and tidied it; this side only reads what it draws and plays, and ignores the rest.

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Reel {
    pub tracks: Vec<Lane>,
    pub subtitles: Vec<Line>,
}

/// A track: `video` (videos and pictures), `audio` or `text`. Later tracks are drawn over earlier ones.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Lane {
    pub kind: String,
    pub clips: Vec<Piece>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Piece {
    pub id: String,
    /// `video`, `image`, `audio` or `text`.
    pub kind: String,
    pub source: Option<Media>,
    /// On the reel's clock, in milliseconds: when it begins and how long it lasts; `trim` skips into its media.
    pub start: i64,
    pub duration: i64,
    pub trim: i64,
    pub volume: f64,
    pub text: String,
    /// The middle of a text in percent of the picture, its height in pixels of a 1080 wide picture, `#rrggbb`.
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub color: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Media {
    pub url: String,
}

/// A subtitle cue.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Line {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

impl Piece {
    pub fn end(&self) -> i64 {
        self.start + self.duration
    }

    /// The address of its media, when it has one.
    pub fn url(&self) -> Option<&str> {
        self.source
            .as_ref()
            .map(|s| s.url.trim())
            .filter(|u| !u.is_empty())
    }
}

impl Reel {
    pub fn parse(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("The timeline is not readable: {e}"))
    }

    /// Where the last clip or cue ends.
    pub fn length(&self) -> i64 {
        let clips = self.tracks.iter().flat_map(|t| &t.clips).map(Piece::end);
        clips
            .chain(self.subtitles.iter().map(|c| c.end))
            .max()
            .unwrap_or(0)
            .max(0)
    }

    /// Every clip that plays media (a video, a picture or a sound), in drawing order.
    pub fn with_media(&self) -> impl Iterator<Item = &Piece> {
        self.tracks
            .iter()
            .filter(|t| t.kind == "video" || t.kind == "audio")
            .flat_map(|t| &t.clips)
            .filter(|c| c.url().is_some() && c.duration > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeline_is_read_and_measured() {
        let r = Reel::parse(
            r#"{ "aspect": "9:16", "tracks": [
                { "kind": "video", "clips": [
                    { "id": "a", "kind": "video", "start": 0, "duration": 4000, "source": { "url": " https://x/a.mp4 " } },
                    { "id": "b", "kind": "video", "start": 4000, "duration": 1000, "source": { "url": " " } },
                    { "id": "c", "kind": "image", "start": 5000, "duration": 0, "source": { "url": "https://x/c.png" } } ] },
                { "kind": "text", "clips": [ { "id": "t", "kind": "text", "start": 1000, "duration": 500, "text": "Hi" } ] },
                { "kind": "audio", "clips": [ { "id": "m", "kind": "audio", "start": 0, "duration": 3000, "source": { "url": "/m.mp3" } } ] } ],
              "subtitles": [ { "start": 0, "end": 7000, "text": "Hello" } ], "voice": { "wpm": 150 } }"#,
        )
        .unwrap();
        assert_eq!(r.length(), 7000);
        let ids: Vec<&str> = r.with_media().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["a", "m"]);
        assert_eq!(r.tracks[0].clips[0].url(), Some("https://x/a.mp4"));
        assert_eq!(r.tracks[0].clips[1].url(), None);
        assert_eq!(r.tracks[1].clips[0].url(), None);
        assert_eq!(Reel::parse("{}").unwrap().length(), 0);
        assert!(
            Reel::parse("[")
                .unwrap_err()
                .starts_with("The timeline is not readable")
        );
    }
}
