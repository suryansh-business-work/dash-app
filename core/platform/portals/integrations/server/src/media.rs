//! Speech, pictures and transcripts that a provider makes for the portals: `tts.speak`, `image.generate` and
//! `stt.transcribe`, asked like any other work through a connection (`requests_in.rs`, `ops.rs`).
//!
//! - The connection: the one named, else the first one that is switched on, working and shared with the asking portal
//!   among those whose provider can do it (ones kept for the portal first, then defaults, then the oldest). OpenAI (an
//!   AI connection) does all three; ElevenLabs (speech) reads aloud and writes down; Deepgram (speech) writes down;
//!   Sarvam (speech) does both in the languages of India, but writes down clips of at most 30 seconds.
//! - A file made here goes back inside the answer (`file: { name, mime, size, data }`, base64, at most 8 MB). The
//!   asking portal keeps it among its own files, which tells Uploads; nothing is kept here.
//! - A recording is read from its https address on the open internet: OpenAI is sent the bytes (at most 25 MB),
//!   Sarvam too, Deepgram and ElevenLabs fetch it themselves. The transcript comes back in timed pieces and as WebVTT.

use crate::http::{Ctx, Req, provider_message, truncate};
use crate::lookups::read;
use crate::ops::text;
use crate::store::{self, Conn};
use crate::{Integrations, ai_defaults, attachments, dispatch, ops, storage};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

pub const KINDS: [&str; 3] = ["tts.speak", "image.generate", "stt.transcribe"];
/// The largest file made here that goes back in an answer.
pub const MAX_FILE: usize = 8 * 1024 * 1024;
/// The largest recording OpenAI writes down.
pub const MAX_RECORDING: usize = 25 * 1024 * 1024;
pub const SPEAK_CHARS: usize = 4096;
pub const PROMPT_CHARS: usize = 4000;
const SPEAK_WAIT: Duration = Duration::from_secs(120);
const DRAW_WAIT: Duration = Duration::from_secs(180);
const LISTEN_WAIT: Duration = Duration::from_secs(600);
pub const OPENAI_VOICES: [&str; 13] = [
    "alloy", "ash", "ballad", "cedar", "coral", "echo", "fable", "marin", "nova", "onyx", "sage",
    "shimmer", "verse",
];
pub const SIZES: [&str; 4] = ["1024x1024", "1024x1536", "1536x1024", "auto"];
/// ElevenLabs' own first voice, when none is named.
const ELEVEN_VOICE: &str = "21m00Tcm4TlvDq8Ry4Ws";
/// A piece of a transcript holds two lines of 42.
const PIECE_CHARS: usize = 84;
const PROVIDERS: [&str; 4] = ["openai", "elevenlabs", "deepgram", "sarvam"];
/// The languages Sarvam speaks; Odia is `od` there.
const SARVAM_SPEAKS: [&str; 11] = [
    "bn", "en", "gu", "hi", "kn", "ml", "mr", "od", "pa", "ta", "te",
];
const SARVAM_CHARS: usize = 2500;

pub fn is_media(kind: &str) -> bool {
    KINDS.contains(&kind)
}

/// Can a connection to this provider do this kind of work?
pub fn serves(provider: &str, kind: &str) -> bool {
    match kind {
        "tts.speak" => matches!(provider, "openai" | "elevenlabs" | "sarvam"),
        "image.generate" => provider == "openai",
        "stt.transcribe" => PROVIDERS.contains(&provider),
        _ => false,
    }
}

fn what(kind: &str) -> &'static str {
    match kind {
        "tts.speak" => "speech",
        "image.generate" => "picture",
        _ => "transcript",
    }
}

fn shared_with(d: &Document, portal: &str) -> bool {
    d.get_array("portals")
        .is_ok_and(|a| a.iter().any(|p| p.as_str() == Some(portal)))
}

/// The connection that does a piece of work: the one named, else the first usable one that can.
pub async fn pick(
    records: &Records,
    org: &str,
    portal: &str,
    requester: &str,
    id: &str,
    kind: &str,
) -> Result<Document, String> {
    // The organization may have chosen who does this, unless a connection is kept for the portal that asks.
    let (chosen, _) = ai_defaults::media(&records.db, org, kind).await?;
    let able: Vec<&str> = PROVIDERS.into_iter().filter(|p| serves(p, kind)).collect();
    let mut q = doc! { "org": org, "provider": { "$in": able } };
    if !id.is_empty() {
        q.insert("_id", id);
    }
    let found: Vec<Document> = store::coll(&records.db)
        .find(q)
        .sort(doc! { "isDefault": -1, "createdAt": 1, "_id": 1 })
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let (mine, rest): (Vec<_>, Vec<_>) = found.iter().partition(|d| shared_with(d, portal));
    // Sarvam writes down short clips only, so it does when nothing else can.
    let short = |d: &&Document| kind == "stt.transcribe" && d.get_str("provider") == Ok("sarvam");
    let (last, first): (Vec<_>, Vec<_>) = mine.into_iter().chain(rest).partition(short);
    let chosen = |d: &&Document| d.get_str("_id") == Ok(chosen.as_str()) || shared_with(d, portal);
    let (first, others): (Vec<_>, Vec<_>) = first.into_iter().partition(chosen);
    let mut why = None;
    for d in first.into_iter().chain(others).chain(last) {
        match dispatch::usable(d, portal, requester, what(kind)) {
            Ok(()) => return Ok(d.clone()),
            Err(e) => {
                why.get_or_insert(e);
            }
        }
    }
    Err(why.unwrap_or_else(|| {
        if id.is_empty() {
            let others = if kind == "image.generate" {
                ""
            } else {
                ", ElevenLabs or Sarvam"
            };
            format!(
                "No connection makes a {}: add OpenAI{others} in Integrations.",
                what(kind)
            )
        } else {
            format!("This connection cannot make a {}.", what(kind))
        }
    }))
}

pub async fn work(ctx: &Ctx, conn: &Conn, kind: &str, args: &Value) -> Result<Value, String> {
    if !serves(&conn.provider.id, kind) {
        return Err(format!(
            "{} cannot make a {}.",
            conn.provider.name,
            what(kind)
        ));
    }
    match kind {
        "tts.speak" => speak(ctx, conn, args).await,
        "image.generate" => draw(ctx, conn, args).await,
        _ => listen(ctx, conn, args).await,
    }
}

/* ---------------------------------- checks --------------------------------- */

/// A model name the portal chose, or the default.
fn model_or(args: &Value, default: &str) -> Result<String, String> {
    let m = text(args, "model");
    if m.is_empty() {
        return Ok(default.to_owned());
    }
    let fine = m.len() <= 60
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if fine {
        Ok(m)
    } else {
        Err("The model's name has characters no model has.".into())
    }
}

/// A language like `en`, `hi` or `en-US`; empty when none is asked for.
fn language(args: &Value) -> Result<String, String> {
    let l = text(args, "language");
    let fine = l.len() <= 20 && l.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    if fine {
        Ok(l)
    } else {
        Err("Write the language like en or hi.".into())
    }
}

/// The language as Sarvam names it: `hi` and `hi-US` are `hi-IN`.
fn of_india(lang: &str) -> String {
    let l = lang.split('-').next().unwrap_or_default().to_lowercase();
    format!("{}-IN", if l == "or" { "od" } else { l.as_str() })
}

fn sarvam(ctx: &Ctx, conn: &Conn, path: &str) -> Req {
    ctx.http
        .post(ctx.url(&format!("https://api.sarvam.ai/{path}")))
        .header("api-subscription-key", conn.secret("api_key"))
}

/// Sarvam's speech comes as base64 inside JSON.
async fn sarvam_speaks(
    ctx: &Ctx,
    conn: &Conn,
    args: &Value,
    input: &str,
    lang: &str,
) -> Result<(Vec<u8>, String, String), String> {
    if input.chars().count() > SARVAM_CHARS {
        return Err(format!(
            "Sarvam reads at most {SARVAM_CHARS} characters aloud at once."
        ));
    }
    let hindi = input.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c));
    let lang = of_india(match lang {
        "" if hindi => "hi",
        "" => "en",
        named => named,
    });
    if !SARVAM_SPEAKS.contains(&&lang[..lang.len() - 3]) {
        return Err("Sarvam speaks English and ten languages of India.".into());
    }
    let own = |key: &str, default: &str| {
        let v = conn.cfg(key);
        if v.is_empty() { default.to_owned() } else { v }
    };
    let voice = text(args, "voice").to_lowercase();
    let voice = if voice.is_empty() {
        own("voice", "shubh")
    } else {
        voice
    };
    let model = model_or(args, &own("voice_model", "bulbul:v3"))?;
    let mut body = json!({ "text": input, "language_code": lang, "model": model, "speaker": voice,
        "output_audio_codec": "mp3" });
    if let Some(s) = args["speed"].as_f64() {
        body["pace"] = json!(s.clamp(0.5, 2.0));
    }
    let who = &conn.provider.name;
    let req = sarvam(ctx, conn, "text-to-speech").json(&body);
    let v = read(who, req.timeout(SPEAK_WAIT)).await;
    let v = v.map_err(|f| f.message)?;
    let said = v["audios"][0].as_str().unwrap_or_default();
    let bytes = STANDARD.decode(said).unwrap_or_default();
    if bytes.is_empty() {
        return Err(format!("{who} gave back nothing."));
    }
    Ok((bytes, voice, model))
}

fn openai(ctx: &Ctx, conn: &Conn, path: &str) -> Req {
    let mut req = ctx
        .http
        .post(ctx.url(&format!("https://api.openai.com{path}")))
        .bearer_auth(conn.secret("api_key"));
    if !conn.cfg("organization").is_empty() {
        req = req.header("OpenAI-Organization", conn.cfg("organization"));
    }
    req
}

/// The file in the shape an answer carries it.
pub fn file(name: &str, mime: &str, bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!(
            "The file made is larger than {} MB.",
            MAX_FILE / 1024 / 1024
        ));
    }
    Ok(json!({ "name": name, "mime": mime, "size": bytes.len(), "data": STANDARD.encode(bytes) }))
}

/// The bytes of a provider's answer, or what it said was wrong.
async fn bytes_of(who: &str, req: Req) -> Result<Vec<u8>, String> {
    let res = req
        .send()
        .await
        .map_err(|e| format!("{who} did not answer: {e}"))?;
    let status = res.status();
    if !status.is_success() {
        let said = res.text().await.unwrap_or_default();
        let body: Value = serde_json::from_str(&said).unwrap_or(Value::Null);
        let why = provider_message(&body).unwrap_or_else(|| truncate(&said, 200));
        return Err(format!("{who} answered {} {why}", status.as_u16())
            .trim_end()
            .to_owned());
    }
    let bytes = res
        .bytes()
        .await
        .map_err(|_| format!("{who}'s answer broke off."))?;
    if bytes.is_empty() {
        return Err(format!("{who} gave back nothing."));
    }
    Ok(bytes.to_vec())
}

/* ---------------------------------- speech ---------------------------------- */

/// How long an MP3 plays, from its first frame's bit rate (the providers send a constant one).
pub fn mp3_ms(b: &[u8]) -> Option<u64> {
    let mut i = 0;
    if b.len() >= 10 && &b[..3] == b"ID3" {
        let size = b[6..10]
            .iter()
            .fold(0usize, |n, x| (n << 7) | usize::from(x & 0x7f));
        i = 10 + size;
    }
    while i + 4 <= b.len() && !(b[i] == 0xFF && b[i + 1] & 0xE0 == 0xE0) {
        i += 1;
    }
    let h = b.get(i..i + 4)?;
    let (version, layer) = ((h[1] >> 3) & 3, (h[1] >> 1) & 3);
    if layer != 1 || version == 1 {
        return None;
    }
    const FIRST: [u64; 16] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
    ];
    const SECOND: [u64; 16] = [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
    ];
    let table = if version == 3 { FIRST } else { SECOND };
    let kbps = table[usize::from(h[2] >> 4)];
    (kbps > 0).then(|| (b.len() - i) as u64 * 8 / kbps)
}

/// About how long a text takes to say: 150 words a minute.
pub fn guess_ms(said: &str, speed: f64) -> u64 {
    let words = said.split_whitespace().count() as f64;
    (words * 400.0 / speed.max(0.25)).round() as u64
}

async fn speak(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let input = text(args, "text");
    if input.is_empty() {
        return Err("Write what the voice says.".into());
    }
    if input.chars().count() > SPEAK_CHARS {
        return Err(format!(
            "At most {SPEAK_CHARS} characters are read aloud at once."
        ));
    }
    let speed = args["speed"].as_f64();
    if speed.is_some_and(|s| !(0.25..=4.0).contains(&s)) {
        return Err("The speed is between 0.25 and 4.".into());
    }
    let lang = language(args)?;
    let voice = text(args, "voice");
    let done = |bytes: &[u8], voice: String, model: String| -> Result<Value, String> {
        let ms = mp3_ms(bytes).unwrap_or_else(|| guess_ms(&input, speed.unwrap_or(1.0)));
        Ok(
            json!({ "file": file("speech.mp3", "audio/mpeg", bytes)?, "ms": ms, "voice": voice, "model": model,
            "provider": conn.provider.name }),
        )
    };
    if conn.provider.id == "sarvam" {
        let (bytes, voice, model) = sarvam_speaks(ctx, conn, args, &input, &lang).await?;
        return done(&bytes, voice, model);
    }
    let (req, voice, model) = if conn.provider.id == "openai" {
        let voice = if voice.is_empty() {
            "alloy".to_owned()
        } else {
            voice.to_lowercase()
        };
        if !OPENAI_VOICES.contains(&voice.as_str()) {
            return Err(format!("OpenAI has no voice called {voice}."));
        }
        let model = model_or(args, "gpt-4o-mini-tts")?;
        let mut body =
            json!({ "model": model, "input": input, "voice": voice, "response_format": "mp3" });
        if let Some(s) = speed {
            body["speed"] = json!(s);
        }
        if !lang.is_empty() && model.starts_with("gpt-") {
            body["instructions"] = json!(format!("Speak in the language {lang}."));
        }
        (
            openai(ctx, conn, "/v1/audio/speech").json(&body),
            voice,
            model,
        )
    } else {
        let voice = if voice.is_empty() {
            ELEVEN_VOICE.to_owned()
        } else {
            voice
        };
        if voice.len() > 40 || !voice.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("Give the id of an ElevenLabs voice.".into());
        }
        let model = model_or(args, "eleven_multilingual_v2")?;
        let mut body = json!({ "text": input, "model_id": model });
        if !lang.is_empty() {
            body["language_code"] = json!(lang);
        }
        if let Some(s) = speed {
            body["voice_settings"] = json!({ "speed": s.clamp(0.7, 1.2) });
        }
        let url = format!(
            "https://api.elevenlabs.io/v1/text-to-speech/{voice}?output_format=mp3_44100_128"
        );
        let req = ctx
            .http
            .post(ctx.url(&url))
            .header("xi-api-key", conn.secret("api_key"))
            .json(&body);
        (req, voice, model)
    };
    let bytes = bytes_of(&conn.provider.name, req.timeout(SPEAK_WAIT)).await?;
    done(&bytes, voice, model)
}

/* --------------------------------- pictures --------------------------------- */

async fn draw(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let prompt = text(args, "prompt");
    if prompt.is_empty() {
        return Err("Say what the picture shows.".into());
    }
    if prompt.chars().count() > PROMPT_CHARS {
        return Err(format!("Say it in at most {PROMPT_CHARS} characters."));
    }
    let size = text(args, "size");
    let size = if size.is_empty() {
        "1024x1024"
    } else {
        SIZES
            .into_iter()
            .find(|s| *s == size)
            .ok_or("The size is 1024x1024, 1024x1536, 1536x1024 or auto.")?
    };
    let model = model_or(args, "gpt-image-1")?;
    let mut body = json!({ "model": model, "prompt": prompt, "n": 1 });
    if model.starts_with("dall-e") {
        body["response_format"] = json!("b64_json");
        body["size"] = json!(match size {
            "1024x1536" if model == "dall-e-3" => "1024x1792",
            "1536x1024" if model == "dall-e-3" => "1792x1024",
            _ => "1024x1024",
        });
    } else {
        body["size"] = json!(size);
        body["output_format"] = json!("jpeg");
        body["output_compression"] = json!(85);
    }
    let quality = text(args, "quality");
    if ["low", "medium", "high", "standard", "hd"].contains(&quality.as_str()) {
        body["quality"] = json!(quality);
    }
    let who = &conn.provider.name;
    let req = openai(ctx, conn, "/v1/images/generations")
        .json(&body)
        .timeout(DRAW_WAIT);
    let v = read(who, req).await.map_err(|f| f.message)?;
    let made = &v["data"][0];
    let b64 = made["b64_json"]
        .as_str()
        .ok_or_else(|| format!("{who} gave back no picture."))?;
    let bytes = STANDARD
        .decode(b64)
        .map_err(|_| "The picture could not be read.".to_owned())?;
    let mime = portal_engine::files::sniff(&bytes, "picture")
        .filter(|m| m.starts_with("image/"))
        .ok_or_else(|| format!("{who}'s answer is not a picture."))?;
    let ext = match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    };
    let (width, height) = portal_engine::files::dimensions(&bytes).unwrap_or((0, 0));
    Ok(
        json!({ "file": file(&format!("picture.{ext}"), mime, &bytes)?, "width": width, "height": height,
        "model": model, "revisedPrompt": made["revised_prompt"], "provider": who }),
    )
}

/* -------------------------------- transcripts ------------------------------- */

/// One timed piece of a transcript, in milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub start: u64,
    pub end: u64,
    pub text: String,
    pub speaker: String,
}

impl Piece {
    fn json(&self) -> Value {
        let mut v = json!({ "start": self.start, "end": self.end, "text": self.text });
        if !self.speaker.is_empty() {
            v["speaker"] = json!(self.speaker);
        }
        v
    }
}

fn ms(seconds: &Value) -> u64 {
    (seconds.as_f64().unwrap_or(0.0).max(0.0) * 1000.0).round() as u64
}

fn stamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// The pieces as a WebVTT file.
pub fn vtt(pieces: &[Piece]) -> String {
    let mut out = String::from("WEBVTT\n");
    for p in pieces {
        let words = p.text.replace("-->", "->");
        let said = if p.speaker.is_empty() {
            words
        } else {
            format!("<v {}>{words}", p.speaker.replace(['<', '>'], ""))
        };
        out += &format!("\n{} --> {}\n{said}\n", stamp(p.start), stamp(p.end));
    }
    out
}

/// Words with their times put together into pieces: at the end of a sentence, when a piece is full, or when the
/// speaker changes.
pub fn group(words: &[Value]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut now: Option<Piece> = None;
    for w in words {
        let kind = w["type"].as_str().unwrap_or("word");
        let said = w["text"].as_str().unwrap_or_default();
        if kind == "audio_event" {
            continue;
        }
        let speaker = w["speaker_id"].as_str().unwrap_or_default();
        if kind == "spacing" {
            if let Some(p) = now.as_mut() {
                p.text.push(' ');
            }
            continue;
        }
        let other = now.as_ref().is_some_and(|p| p.speaker != speaker);
        let full = now
            .as_ref()
            .is_some_and(|p| p.text.chars().count() + said.chars().count() > PIECE_CHARS);
        if other || full {
            out.extend(now.take());
        }
        let p = now.get_or_insert_with(|| Piece {
            start: ms(&w["start"]),
            end: 0,
            text: String::new(),
            speaker: speaker.to_owned(),
        });
        p.text.push_str(said);
        p.end = ms(&w["end"]);
        if said.ends_with(['.', '!', '?']) {
            out.extend(now.take());
        }
    }
    out.extend(now);
    for p in &mut out {
        p.text = p.text.trim().to_owned();
    }
    out.retain(|p| !p.text.is_empty());
    out
}

async fn listen(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let link = text(args, "url");
    let fine = url::Url::parse(&link)
        .is_ok_and(|u| u.scheme() == "https" && u.username().is_empty() && u.password().is_none());
    if !fine {
        return Err("Give the https address of the recording.".into());
    }
    let asked = language(args)?;
    let who = conn.provider.name.as_str();
    let (pieces, said, lang, seconds, model) = match conn.provider.id.as_str() {
        "openai" => {
            let f = attachments::fetch(ctx, &link, MAX_RECORDING).await?;
            let model = model_or(args, "whisper-1")?;
            let prompt = text(args, "prompt");
            let mut fields = vec![
                ("model", model.as_str()),
                ("response_format", "verbose_json"),
                ("timestamp_granularities[]", "segment"),
            ];
            if !asked.is_empty() {
                fields.push(("language", &asked));
            }
            if !prompt.is_empty() {
                fields.push(("prompt", &prompt));
            }
            let (kind, body) = storage::multipart(&fields, &f.name, &f.mime, &f.bytes);
            let req = openai(ctx, conn, "/v1/audio/transcriptions")
                .header("content-type", kind)
                .body(body)
                .timeout(LISTEN_WAIT);
            let v = read(who, req).await.map_err(|f| f.message)?;
            let pieces = v["segments"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| Piece {
                    start: ms(&s["start"]),
                    end: ms(&s["end"]),
                    text: s["text"].as_str().unwrap_or_default().trim().to_owned(),
                    speaker: String::new(),
                })
                .filter(|p| !p.text.is_empty())
                .collect();
            let lang = v["language"].as_str().map_or(asked, str::to_owned);
            (
                pieces,
                v["text"].clone(),
                lang,
                v["duration"].clone(),
                model,
            )
        }
        "sarvam" => {
            let f = attachments::fetch(ctx, &link, MAX_RECORDING).await?;
            let model = model_or(args, "saaras:v4")?;
            let lang = if asked.is_empty() {
                "unknown".to_owned()
            } else {
                of_india(&asked)
            };
            let fields = [
                ("model", model.as_str()),
                ("language_code", &lang),
                ("timestamp_granularity", "word"),
            ];
            let (kind, body) = storage::multipart(&fields, &f.name, &f.mime, &f.bytes);
            let req = sarvam(ctx, conn, "speech-to-text")
                .header("content-type", kind)
                .body(body)
                .timeout(LISTEN_WAIT);
            let v = read(who, req).await.map_err(|f| f.message)?;
            let mut words = Vec::new();
            for w in v["words"].as_array().into_iter().flatten() {
                if !words.is_empty() {
                    words.push(json!({ "type": "spacing" }));
                }
                words.push(w.clone());
            }
            let end = words.last().map_or(Value::Null, |w| w["end"].clone());
            let lang = v["language_code"].as_str().unwrap_or(&asked).to_owned();
            (group(&words), v["transcript"].clone(), lang, end, model)
        }
        "deepgram" => {
            let model = model_or(args, &conn.cfg("model"))?;
            let lang = if asked.is_empty() {
                conn.cfg("language")
            } else {
                asked
            };
            let mut ask = vec![
                ("model", model.clone()),
                ("smart_format", "true".to_owned()),
                ("punctuate", "true".to_owned()),
                ("utterances", "true".to_owned()),
                ("diarize", "true".to_owned()),
            ];
            ask.push(if lang.is_empty() {
                ("detect_language", "true".to_owned())
            } else {
                ("language", lang.clone())
            });
            let req = ctx
                .http
                .post(ctx.url("https://api.deepgram.com/v1/listen"))
                .header("Authorization", format!("Token {}", conn.secret("api_key")))
                .query(&ask)
                .json(&json!({ "url": link }))
                .timeout(LISTEN_WAIT);
            let v = read(who, req).await.map_err(|f| f.message)?;
            let heard = &v["results"]["channels"][0];
            let pieces = v["results"]["utterances"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|u| Piece {
                    start: ms(&u["start"]),
                    end: ms(&u["end"]),
                    text: u["transcript"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .to_owned(),
                    speaker: u["speaker"]
                        .as_u64()
                        .map(|n| format!("Speaker {}", n + 1))
                        .unwrap_or_default(),
                })
                .filter(|p| !p.text.is_empty())
                .collect();
            let found = heard["detected_language"].as_str();
            let lang = found.map_or(lang, str::to_owned);
            (
                pieces,
                heard["alternatives"][0]["transcript"].clone(),
                lang,
                v["metadata"]["duration"].clone(),
                model,
            )
        }
        _ => {
            let model = model_or(args, &conn.cfg("model"))?;
            let lang = if asked.is_empty() {
                conn.cfg("language")
            } else {
                asked
            };
            let mut fields = vec![
                ("model_id", model.as_str()),
                ("cloud_storage_url", link.as_str()),
                ("diarize", "true"),
            ];
            if !lang.is_empty() {
                fields.push(("language_code", &lang));
            }
            let (kind, body) = storage::form_data(&fields);
            let req = ctx
                .http
                .post(ctx.url("https://api.elevenlabs.io/v1/speech-to-text"))
                .header("xi-api-key", conn.secret("api_key"))
                .header("content-type", kind)
                .body(body)
                .timeout(LISTEN_WAIT);
            let v = read(who, req).await.map_err(|f| f.message)?;
            let words = v["words"].as_array().cloned().unwrap_or_default();
            let pieces = group(&words);
            let end = words.last().map_or(Value::Null, |w| w["end"].clone());
            let lang = v["language_code"].as_str().map_or(lang, str::to_owned);
            (pieces, v["text"].clone(), lang, end, model)
        }
    };
    let all: Vec<Value> = pieces.iter().map(Piece::json).collect();
    Ok(
        json!({ "text": said.as_str().unwrap_or_default().trim(), "language": lang, "seconds": seconds,
        "segments": all, "vtt": vtt(&pieces), "provider": who, "model": model }),
    )
}

/* --------------------------------- MCP tools -------------------------------- */

/// A file in an answer is kept among this portal's files for an AI client, which reads it by its address.
async fn keep(records: &Records, org: &str, by: &str, v: &mut Value) -> ApiResult<()> {
    let Some(data) = v["file"]["data"].as_str() else {
        return Ok(());
    };
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| ApiError::internal(&"the file could not be read"))?;
    let name = v["file"]["name"].as_str().unwrap_or("file").to_owned();
    let mime = v["file"]["mime"].as_str().unwrap_or_default().to_owned();
    let meta = portal_engine::files::save(records, org, by, &name, &mime, &bytes).await?;
    v["file"] = json!({ "id": meta.id, "name": meta.name, "mime": meta.mime, "size": meta.size,
        "url": format!("/api/o/{org}/files/{}", meta.id) });
    Ok(())
}

async fn go(
    ext: &Integrations,
    call: &ToolCall,
    connection: &str,
    kind: &str,
    args: Value,
) -> ApiResult<Value> {
    let refused = |e: String| ApiError::bad_request(truncate(&e, 400));
    let records = &call.state.records;
    let by = &call.actor.email;
    let found = pick(
        records,
        &call.org,
        "integrations",
        "Integrations",
        connection.trim(),
        kind,
    )
    .await
    .map_err(refused)?;
    let mut v = ops::run_on(ext, records, &found, by, kind, &args)
        .await
        .map_err(refused)?;
    keep(records, &call.org, by, &mut v).await?;
    Ok(v)
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Speak {
    /// The id of an OpenAI, ElevenLabs or Sarvam connection; the first usable one when left out.
    #[serde(default)]
    connection: String,
    /// What the voice says, at most 4096 characters.
    text: String,
    /// OpenAI: alloy, ash, ballad, cedar, coral, echo, fable, marin, nova, onyx, sage, shimmer or verse. ElevenLabs:
    /// the voice id. Sarvam: shubh, priya, ritu, rahul or another of its voices.
    #[serde(default)]
    voice: String,
    /// Like en or hi.
    #[serde(default)]
    language: String,
    /// 0.25 to 4; 1 is normal.
    #[serde(default)]
    speed: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Draw {
    /// The id of an OpenAI connection; the first usable one when left out.
    #[serde(default)]
    connection: String,
    /// What the picture shows, at most 4000 characters.
    prompt: String,
    /// 1024x1024 (default), 1024x1536 (portrait), 1536x1024 (landscape) or auto.
    #[serde(default)]
    size: String,
    /// gpt-image-1 when left out; dall-e-3 works too.
    #[serde(default)]
    model: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Listen {
    /// The id of an OpenAI, Deepgram, ElevenLabs or Sarvam (at most 30 seconds) connection; the first usable one when left out.
    #[serde(default)]
    connection: String,
    /// The https address of the recording (audio or video), on the open internet.
    url: String,
    /// Like en or hi; found out by itself when left out.
    #[serde(default)]
    language: String,
}

pub fn tools(ext: &Arc<Integrations>) -> Vec<McpTool> {
    let [a, b, c] = std::array::from_fn(|_| ext.clone());
    vec![
        McpTool::write(
            "speak_text",
            "Read a text aloud with the organization's OpenAI, ElevenLabs or Sarvam connection (Sarvam speaks the languages of India). The MP3 is kept among this \
             portal's files for a day; the answer has its address and how long it plays. It costs money.",
            move |call: ToolCall, s: Speak| {
                let ext = a.clone();
                async move {
                    let args = json!({ "text": s.text, "voice": s.voice, "language": s.language, "speed": s.speed });
                    go(&ext, &call, &s.connection, "tts.speak", args).await
                }
            },
        ),
        McpTool::write(
            "generate_image",
            "Make a picture from a description with the organization's OpenAI connection. The picture is kept among \
             this portal's files for a day; the answer has its address. It costs money.",
            move |call: ToolCall, d: Draw| {
                let ext = b.clone();
                async move {
                    let args = json!({ "prompt": d.prompt, "size": d.size, "model": d.model });
                    go(&ext, &call, &d.connection, "image.generate", args).await
                }
            },
        ),
        McpTool::write(
            "transcribe_recording_timed",
            "Write down what is said in a recording, in timed pieces and as WebVTT, with the organization's OpenAI, \
             Deepgram or ElevenLabs connection. It costs money.",
            move |call: ToolCall, l: Listen| {
                let ext = c.clone();
                async move {
                    let args = json!({ "url": l.url, "language": l.language });
                    go(&ext, &call, &l.connection, "stt.transcribe", args).await
                }
            },
        ),
    ]
}
