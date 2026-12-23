//! What a provider makes for a reel: the voiceover read aloud from its script (`tts.speak`) and pictures made from
//! words (`image.generate`). Marketing holds no key: it asks Integrations (`marketing.connection-requests.created`)
//! and hears `integrations.connection-answers.created`. A file that comes back is kept by this portal
//! (`portal_engine::blobs`, never swept) and goes on the timeline by its address, `/api/o/{org}/reels/files/{id}`,
//! which members of the organization open.

use super::timeline::{Clip, Source, Timeline};
use super::{Reel, Saved, load, save_timeline, voice};
use crate::common::{fields, refuse};
use portal_engine::asks::{Asked, Line, file_of};
use portal_engine::blobs::{self, Blob};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// How Marketing asks Integrations.
pub const LINE: Line = Line {
    portal: "marketing",
    table: "marketing_connection_requests",
    fallback: "Integrations could not make it.",
};
/// Reading a script aloud takes seconds, a picture up to a few minutes.
const SPEAK_WAIT: Duration = Duration::from_secs(150);
const DRAW_WAIT: Duration = Duration::from_secs(200);
/// The script read aloud at once: what the speech providers take.
const SPEAK_CHARS: usize = 4096;
const PROMPT_CHARS: usize = 4000;
pub const VOICE_LABEL: &str = "Voiceover";

#[derive(Deserialize, JsonSchema, Default)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct SpeakIn {
    /// One of OpenAI's voices (alloy, ash, ballad, cedar, coral, echo, fable, marin, nova, onyx, sage, shimmer,
    /// verse) or an ElevenLabs voice id; alloy when left out.
    pub voice: String,
    /// 0.5 to 2; 1 is normal.
    pub speed: Option<f64>,
    /// The reel's `version` you worked from.
    pub rev: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct DrawIn {
    /// What the picture shows, in up to 4,000 characters.
    pub prompt: String,
    /// square, portrait or landscape; the reel's own shape when left out.
    #[serde(default)]
    pub shape: Option<String>,
}

/// Keeps a file Integrations made.
async fn keep(
    records: &Records,
    org: &str,
    kind: &str,
    name: &str,
    data: &Value,
    by: &str,
) -> ApiResult<Blob> {
    let (_, mime, bytes) = file_of(data)?;
    Ok(blobs::put(&records.db, org, kind, name, &mime, &bytes, by).await?)
}

fn address(org: &str, b: &Blob) -> String {
    format!("/api/o/{org}/reels/files/{}", b.id)
}

fn file_name(reel: &Reel, what: &str, ext: &str) -> String {
    let name = crate::util::text(&reel.rec.values, "name").unwrap_or_else(|| "Reel".into());
    format!("{name} {what}.{ext}")
}

/// Puts the voice on the first sound track from the start, in place of the voice made before; the subtitles follow
/// the script over the time the voice takes.
pub fn place(t: &mut Timeline, source: Source, ms: i64) {
    let at = t
        .tracks
        .iter()
        .position(|k| k.kind == "audio")
        .unwrap_or_else(|| {
            t.tracks.push(super::timeline::Track {
                id: String::new(),
                kind: "audio".into(),
                name: "Audio".into(),
                clips: Vec::new(),
            });
            t.tracks.len() - 1
        });
    for k in &mut t.tracks {
        k.clips
            .retain(|c| !c.source.as_ref().is_some_and(|s| s.kind == "voice"));
    }
    t.tracks[at].clips.push(Clip {
        kind: "audio".into(),
        label: VOICE_LABEL.into(),
        source: Some(source),
        start: 0,
        duration: ms.max(100),
        volume: 1.0,
        ..Clip::default()
    });
    t.subtitles = voice::spread(&t.voice.script, 0, ms.max(100));
}

/// Reads the reel's script aloud and puts the voice on its sound track, as a new version.
pub async fn speak(
    records: &Records,
    org: &str,
    id: &str,
    a: &SpeakIn,
    by: &str,
) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    let script = reel.timeline.voice.script.trim().to_owned();
    if script.is_empty() {
        return Err(refuse("Write the script first: the voice reads it."));
    }
    if script.chars().count() > SPEAK_CHARS {
        return Err(refuse(format!(
            "A voice reads at most {SPEAK_CHARS} characters at once. Shorten the script."
        )));
    }
    if a.speed.is_some_and(|s| !(0.5..=2.0).contains(&s)) {
        return Err(fields(&[("speed", "Choose a speed from 0.5 to 2")]));
    }
    let voice = a.voice.trim();
    let voice = if voice.is_empty() { "alloy" } else { voice };
    let language = reel.timeline.voice.language.clone();
    let args = json!({ "text": script, "voice": voice, "language": language, "speed": a.speed });
    let asked = Asked {
        kind: "tts.speak",
        connection: "",
        args,
        by,
    };
    let said = LINE.ask_within(records, org, asked, SPEAK_WAIT).await?;
    let blob = keep(
        records,
        org,
        "reel-voice",
        &file_name(&reel, "voiceover", "mp3"),
        &said,
        by,
    )
    .await?;
    let ms = said["ms"].as_i64().filter(|n| *n > 0).unwrap_or_else(|| {
        let words = script.split_whitespace().count() as i64;
        words * 60_000 / i64::from(reel.timeline.voice.wpm.max(60))
    });
    let mut t = reel.timeline.clone();
    t.voice.voice = voice.to_owned();
    let source = Source {
        kind: "voice".into(),
        url: address(org, &blob),
        name: blob.name.clone(),
        mime: blob.mime.clone(),
        thumb: String::new(),
        ms,
    };
    place(&mut t, source, ms);
    let s = Saved {
        rev: a.rev,
        origin: "voice",
        note: "Voiceover read aloud",
        by,
    };
    let saved = save_timeline(records, org, &reel, t, &s).await?;
    let mut v = super::api::out(&saved);
    v["voice"] = json!({ "audio": true, "ms": ms, "voice": voice, "provider": said["provider"] });
    Ok(v)
}

fn size_of(shape: &str) -> ApiResult<&'static str> {
    Ok(match shape {
        "square" | "1:1" => "1024x1024",
        "portrait" | "9:16" | "4:5" => "1024x1536",
        "landscape" | "16:9" => "1536x1024",
        _ => return Err(fields(&[("shape", "Choose square, portrait or landscape")])),
    })
}

/// Makes a picture for a reel from words; it comes back as a `source` to put on a clip.
pub async fn draw(
    records: &Records,
    org: &str,
    id: &str,
    a: &DrawIn,
    by: &str,
) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    let prompt = a.prompt.trim();
    if prompt.is_empty() || prompt.chars().count() > PROMPT_CHARS {
        return Err(fields(&[(
            "prompt",
            "Say what the picture shows, in up to 4,000 characters",
        )]));
    }
    let shape = a.shape.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let size = size_of(shape.unwrap_or(&reel.timeline.aspect))?;
    let args = json!({ "prompt": prompt, "size": size });
    let asked = Asked {
        kind: "image.generate",
        connection: "",
        args,
        by,
    };
    let said = LINE.ask_within(records, org, asked, DRAW_WAIT).await?;
    let (_, mime, _) = file_of(&said)?;
    let ext = mime
        .rsplit('/')
        .next()
        .unwrap_or("jpg")
        .replace("jpeg", "jpg");
    let blob = keep(
        records,
        org,
        "reel-picture",
        &file_name(&reel, "picture", &ext),
        &said,
        by,
    )
    .await?;
    let url = address(org, &blob);
    let short: String = prompt.chars().take(60).collect();
    let source = Source {
        kind: "ai".into(),
        url: url.clone(),
        name: short,
        mime: blob.mime.clone(),
        thumb: url,
        ms: 0,
    };
    Ok(json!({ "source": source, "revisedPrompt": said["revisedPrompt"] }))
}

/// A kept file of a reel, for members of the organization.
pub async fn file(records: &Records, org: &str, id: &str) -> ApiResult<(Blob, Vec<u8>)> {
    blobs::read(&records.db, org, id)
        .await?
        .filter(|(b, _)| b.kind.starts_with("reel-"))
        .ok_or_else(|| ApiError::not_found("This file is not there any more."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_become_picture_sizes() {
        assert_eq!(size_of("square").unwrap(), "1024x1024");
        assert_eq!(size_of("9:16").unwrap(), "1024x1536");
        assert_eq!(size_of("16:9").unwrap(), "1536x1024");
        assert!(size_of("round").is_err());
    }

    #[test]
    fn the_voice_goes_on_the_sound_track_in_place_of_the_last() {
        let mut t = Timeline::blank("9:16");
        t.voice.script = "One. Two.".into();
        let src = |u: &str| Source {
            kind: "voice".into(),
            url: u.into(),
            ..Source::default()
        };
        place(&mut t, src("/a"), 2000);
        place(&mut t, src("/b"), 3000);
        let audio = &t.tracks[1].clips;
        assert_eq!(audio.len(), 1);
        assert_eq!(
            (audio[0].duration, audio[0].label.as_str()),
            (3000, VOICE_LABEL)
        );
        assert_eq!(t.subtitles.last().unwrap().end, 3000);
        // Without a sound track one is added.
        let mut bare = Timeline::blank("9:16");
        bare.tracks.retain(|k| k.kind != "audio");
        place(&mut bare, src("/c"), 50);
        assert_eq!(bare.tracks.last().unwrap().clips[0].duration, 100);
    }
}
