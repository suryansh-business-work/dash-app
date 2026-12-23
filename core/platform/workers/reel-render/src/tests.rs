//! The renderer: the timeline to FFmpeg command builder piece by piece, and whole jobs against stand-ins for Marketing
//! and Uploads. Jobs that really make a video run when FFmpeg is on the PATH (CI installs it) and are skipped otherwise.

use crate::places::Places;
use crate::plan::{Ask, Local, Plan, build, frame, progress, quoted, secs, wrap};
use crate::platform::{Job, Platform};
use crate::render::{Renderer, Tell, Update, file_name};
use crate::timeline::{Piece, Reel};
use axum::body::Bytes;
use axum::extract::{Path as P, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::extension::BoxFuture;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TOKEN: &str = "a-token-of-twenty-four-characters";
const FONT: &str = "/fonts/f.ttf";

fn reel(v: Value) -> Reel {
    serde_json::from_value(v).unwrap()
}

fn local(path: &str, audio: bool) -> Local {
    Local {
        path: path.into(),
        audio,
    }
}

fn ask<'a>(r: &'a Reel, media: &'a HashMap<String, Local>) -> Ask<'a> {
    Ask {
        reel: r,
        aspect: "1:1",
        resolution: "720p",
        format: "mp4",
        subtitles: false,
        font: FONT,
        media,
        dir: "/w/",
        out: "/w/out.mp4",
        threads: 0,
    }
}

fn graph(p: &Plan) -> Vec<String> {
    let at = p.args.iter().position(|a| a == "-filter_complex").unwrap();
    p.args[at + 1].split(';').map(str::to_owned).collect()
}

// ---- The command ----

#[test]
fn shapes_and_sizes_become_even_frames() {
    for (aspect, size, want) in [
        ("9:16", "1080p", (1080, 1920)),
        ("9:16", "720p", (720, 1280)),
        ("16:9", "720p", (1280, 720)),
        ("16:9", "1080p", (1920, 1080)),
        ("4:5", "1080p", (1080, 1350)),
        ("4:5", "720p", (720, 900)),
        ("1:1", "720p", (720, 720)),
    ] {
        assert_eq!(frame(aspect, size).unwrap(), want, "{aspect} {size}");
    }
    assert_eq!(
        frame("9:16", "4k").unwrap_err(),
        "\"4k\" is not a size: pick 720p or 1080p."
    );
    assert_eq!(
        frame("3:2", "720p").unwrap_err(),
        "\"3:2\" is not a shape a reel has."
    );
}

#[test]
fn numbers_texts_and_paths_are_written_the_way_ffmpeg_reads_them() {
    assert_eq!(secs(61_005), "61.005");
    assert_eq!(secs(-5), "0.000");
    assert_eq!(
        quoted("C:\\Users\\a b\\t.txt").unwrap(),
        "'C\\:/Users/a b/t.txt'"
    );
    assert!(quoted("/x/it's").unwrap_err().contains("quote"));
    assert_eq!(wrap("one two three", 7), ["one two", "three"]);
    assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
    assert_eq!(wrap("ab abcdefgh x", 4), ["ab", "abcd", "efgh", "x"]);
    assert_eq!(wrap("a\n\n  b", 0), ["a", "b"]);
    assert!(wrap("   ", 5).is_empty());
    assert_eq!(progress("out_time_us=500000", 1000), Some(50));
    assert_eq!(progress(" out_time_ms=2000000 ", 1000), Some(100));
    assert_eq!(progress("out_time_us=-1", 0), Some(0));
    for other in ["out_time_us=N/A", "frame=1", "progress=end", "nothing"] {
        assert_eq!(progress(other, 1000), None, "{other}");
    }
}

#[test]
fn a_picture_alone_is_the_whole_command() {
    let r = reel(json!({ "tracks": [{ "kind": "video", "clips": [
        { "id": "p", "kind": "image", "start": 0, "duration": 1000, "source": { "url": "/pic" } }] }] }));
    let media = HashMap::from([("p".to_owned(), local("/m/pic", false))]);
    let p = build(&ask(&r, &media)).unwrap();
    let g = [
        "color=c=black:s=720x720:r=30:d=1.000,format=yuv420p[base]",
        "[0:v]loop=loop=-1:size=1:start=0,setpts=N/30/TB,trim=duration=1.000,scale=720:720:force_original_aspect_ratio=increase,crop=720:720,setsar=1,fps=30,format=yuv420p,setpts=PTS-STARTPTS+0.000/TB[v0]",
        "[base][v0]overlay=eof_action=pass:enable='between(t,0.000,1.000)'[o0]",
        "anullsrc=r=48000:cl=stereo,atrim=0:1.000[aout]",
        "[o0]null[vout]",
    ]
    .join(";");
    let mut want: Vec<String> = [
        "-hide_banner",
        "-nostdin",
        "-y",
        "-loglevel",
        "error",
        "-progress",
        "pipe:1",
        "-nostats",
        "-i",
        "/m/pic",
        "-filter_complex",
        &g,
        "-map",
        "[vout]",
        "-map",
        "[aout]",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "23",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "160k",
        "-movflags",
        "+faststart",
        "-r",
        "30",
        "-threads",
        "1",
        "-t",
        "1.000",
        "/w/out.mp4",
    ]
    .map(str::to_owned)
    .to_vec();
    assert_eq!(p.args, want);
    assert_eq!((p.width, p.height, p.length_ms), (720, 720, 1000));
    assert!(p.texts.is_empty());
    let webm = Ask {
        format: "webm",
        threads: 3,
        ..ask(&r, &media)
    };
    let p = build(&webm).unwrap();
    let at = want.iter().position(|a| a == "-c:v").unwrap();
    want.splice(
        at..at + 14,
        [
            "-c:v",
            "libvpx-vp9",
            "-b:v",
            "0",
            "-crf",
            "34",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "libopus",
            "-b:a",
            "128k",
        ]
        .map(str::to_owned),
    );
    let threads = want.iter().position(|a| a == "-threads").unwrap();
    want[threads + 1] = "3".into();
    assert_eq!(p.args, want);
}

#[test]
fn every_kind_of_clip_finds_its_place() {
    let r = reel(json!({
        "tracks": [
            { "kind": "video", "clips": [
                { "id": "v1", "kind": "video", "start": 500, "duration": 3500, "trim": 1250, "volume": 0.8, "source": { "url": "/v1" } },
                { "id": "v2", "kind": "video", "start": 4000, "duration": 1000, "volume": 1.0, "source": { "url": "/v2" } },
                { "id": "v3", "kind": "video", "start": 0, "duration": 1000 },
                { "id": "v4", "kind": "video", "start": 0, "duration": 0, "source": { "url": "/v4" } },
                { "id": "v5", "kind": "video", "start": 0, "duration": 900, "volume": 0.0, "source": { "url": "/v5" } } ] },
            { "kind": "audio", "clips": [
                { "id": "m1", "kind": "audio", "start": 0, "duration": 6000, "trim": 200, "volume": 0.5, "source": { "url": "/m1" } },
                { "id": "m2", "kind": "audio", "start": 0, "duration": 6000, "volume": 0.0, "source": { "url": "/m2" } },
                { "id": "m3", "kind": "audio", "start": 0, "duration": 6000, "volume": 1.0, "source": { "url": "/m3" } },
                { "id": "m4", "kind": "video", "start": 0, "duration": 6000, "volume": 1.0, "source": { "url": "/m4" } } ] },
            { "kind": "text", "clips": [
                { "id": "t1", "kind": "text", "start": 0, "duration": 2000, "text": "Hello world", "x": 50.0, "y": 20.0, "size": 64.0, "color": "#FF0000" },
                { "id": "t2", "kind": "text", "start": 0, "duration": 2000, "text": "  " },
                { "id": "t3", "kind": "video", "start": 0, "duration": 2000, "text": "not a text track's clip" } ] }
        ],
        "subtitles": [
            { "start": 0, "end": 2000, "text": "Hi there" },
            { "start": 3000, "end": 3000, "text": "never shown" },
            { "start": 3000, "end": 4000, "text": " " } ]
    }));
    let media = HashMap::from([
        ("v1".to_owned(), local("/m/v1", true)),
        ("v2".to_owned(), local("/m/v2", false)),
        ("v5".to_owned(), local("/m/v5", true)),
        ("m1".to_owned(), local("/m/m1", true)),
        ("m2".to_owned(), local("/m/m2", true)),
        ("m3".to_owned(), local("/m/m3", false)),
    ]);
    let tall = Ask {
        aspect: "9:16",
        resolution: "1080p",
        subtitles: true,
        ..ask(&r, &media)
    };
    let p = build(&tall).unwrap();
    assert_eq!(p.length_ms, 6000);
    let inputs: Vec<&str> = p
        .args
        .iter()
        .skip(8)
        .take_while(|a| *a != "-filter_complex")
        .map(String::as_str)
        .collect();
    assert_eq!(
        inputs,
        [
            "-ss", "1.250", "-t", "3.500", "-i", "/m/v1", "-ss", "0.000", "-t", "1.000", "-i",
            "/m/v2", "-ss", "0.000", "-t", "0.900", "-i", "/m/v5", "-ss", "0.200", "-t", "6.000",
            "-i", "/m/m1"
        ]
    );
    let g = graph(&p);
    assert_eq!(
        g[1],
        "[0:v]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,setsar=1,fps=30,format=yuv420p,setpts=PTS-STARTPTS+0.500/TB[v0]"
    );
    assert_eq!(
        g[2],
        "[base][v0]overlay=eof_action=pass:enable='between(t,0.500,4.000)'[o0]"
    );
    assert_eq!(
        g[3],
        "[0:a]asetpts=PTS-STARTPTS,volume=0.80,aformat=sample_rates=48000:channel_layouts=stereo,adelay=500:all=1[a0]"
    );
    assert_eq!(
        g[5],
        "[o0][v1]overlay=eof_action=pass:enable='between(t,4.000,5.000)'[o1]"
    );
    assert!(g[7].starts_with("[o1][v2]overlay"));
    assert_eq!(
        g[8],
        "[3:a]asetpts=PTS-STARTPTS,volume=0.50,aformat=sample_rates=48000:channel_layouts=stereo,adelay=0:all=1[a3]"
    );
    assert_eq!(
        g[9],
        "[o2]drawtext=fontfile='/fonts/f.ttf':textfile='/w/text-0.txt':expansion=none:fontsize=64:fontcolor=0xff0000:borderw=4:bordercolor=black@0.6:x=540.0-text_w/2:y=384.0-text_h/2:enable='between(t,0.000,2.000)'[w0]"
    );
    assert_eq!(
        g[10],
        "[w0]drawtext=fontfile='/fonts/f.ttf':textfile='/w/text-1.txt':expansion=none:fontsize=49:fontcolor=white:box=1:boxcolor=black@0.55:boxborderw=12:x=540.0-text_w/2:y=1574.4-text_h/2:enable='between(t,0.000,2.000)'[w1]"
    );
    assert_eq!(
        g[11],
        "[a0][a3]amix=inputs=2:duration=longest:normalize=0,aresample=48000,apad,atrim=0:6.000[aout]"
    );
    assert_eq!(g[12], "[w1]null[vout]");
    assert_eq!(g.len(), 13);
    assert_eq!(
        p.texts,
        [
            ("/w/text-0.txt".to_owned(), "Hello world".to_owned()),
            ("/w/text-1.txt".to_owned(), "Hi there".to_owned()),
        ]
    );
    let quiet = build(&ask(&r, &media)).unwrap();
    assert_eq!(graph(&quiet).len(), 12, "without subtitles");
}

#[test]
fn one_sound_is_padded_to_the_end_and_long_texts_take_lines() {
    let r = reel(json!({ "tracks": [
        { "kind": "audio", "clips": [{ "id": "m", "kind": "audio", "start": 1000, "duration": 1000, "volume": 2.0, "source": { "url": "/m" } }] },
        { "kind": "text", "clips": [{ "id": "t", "kind": "text", "start": 0, "duration": 3000,
            "text": "A long line that will not fit on one row of a square picture at this size", "x": 50.0, "y": 50.0, "size": 120.0, "color": "blue" }] } ] }));
    let media = HashMap::from([("m".to_owned(), local("/m/m", true))]);
    let p = build(&ask(&r, &media)).unwrap();
    let g = graph(&p);
    assert!(g[1].contains("volume=1.00,"), "{}", g[1]);
    assert!(g[1].ends_with("adelay=1000:all=1[a0]"));
    let lines: Vec<&str> = p.texts.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(
        lines,
        [
            "A long line",
            "that will not",
            "fit on one row",
            "of a square",
            "picture at",
            "this size"
        ]
    );
    let ys: Vec<&str> = g[2..8]
        .iter()
        .map(|d| d.split(":y=").nth(1).unwrap().split('-').next().unwrap())
        .collect();
    assert_eq!(ys, ["110.0", "210.0", "310.0", "410.0", "510.0", "610.0"]);
    assert!(g[2].contains(":fontsize=80:fontcolor=white:borderw=4:bordercolor=black@0.6:x=360.0-"));
    assert_eq!(g[8], "[a0]aresample=48000,apad,atrim=0:3.000[aout]");
    assert_eq!(g[9], "[w5]null[vout]");
}

#[test]
fn odd_values_fall_back_to_sensible_ones() {
    let mut r = reel(json!({ "tracks": [
        { "kind": "video", "clips": [{ "id": "v", "kind": "video", "start": 0, "duration": 1000, "source": { "url": "/v" } }] },
        { "kind": "text", "clips": [{ "id": "t", "kind": "text", "start": 0, "duration": 1000, "text": "Hi" }] } ] }));
    r.tracks[0].clips[0].volume = f64::NAN;
    let t: &mut Piece = &mut r.tracks[1].clips[0];
    (t.x, t.y, t.size) = (f64::NAN, f64::INFINITY, f64::NAN);
    let media = HashMap::from([("v".to_owned(), local("/m/v", true))]);
    let g = graph(&build(&ask(&r, &media)).unwrap());
    assert!(
        !g.iter().any(|f| f.contains("[0:a]")),
        "a NaN volume is silent"
    );
    assert!(
        g[3].contains(":fontsize=37:") && g[3].contains(":x=360.0-") && g[3].contains(":y=576.0-"),
        "{}",
        g[3]
    );
}

#[test]
fn what_cannot_be_made_says_why() {
    let empty = reel(json!({ "tracks": [{ "kind": "video", "clips": [] }] }));
    let none = HashMap::new();
    fn says(a: Ask<'_>) -> String {
        build(&a).unwrap_err()
    }
    assert_eq!(
        says(ask(&empty, &none)),
        "The reel is empty: add a clip before exporting it."
    );
    let r = reel(json!({ "tracks": [{ "kind": "video", "clips": [
        { "id": "v", "kind": "video", "start": 0, "duration": 1000, "source": { "url": "/v" } }] }] }));
    assert_eq!(says(ask(&r, &none)), "The media of clip v was not fetched.");
    let m = HashMap::from([("v".to_owned(), local("/m/v", false))]);
    assert!(
        says(Ask {
            format: "avi",
            ..ask(&r, &m)
        })
        .contains("pick mp4 or webm")
    );
    assert!(
        says(Ask {
            aspect: "2:1",
            ..ask(&r, &m)
        })
        .contains("not a shape")
    );
    let audio = reel(json!({ "tracks": [{ "kind": "audio", "clips": [
        { "id": "a", "kind": "audio", "start": 0, "duration": 1000, "source": { "url": "/a" } }] }] }));
    assert_eq!(
        says(ask(&audio, &none)),
        "The media of clip a was not fetched."
    );
    let text = reel(json!({ "tracks": [{ "kind": "text", "clips": [
        { "id": "t", "kind": "text", "start": 0, "duration": 1000, "text": "Hi" }] }] }));
    assert!(
        says(Ask {
            font: "/it's.ttf",
            ..ask(&text, &none)
        })
        .contains("quote")
    );
    assert!(
        says(Ask {
            dir: "/it's",
            ..ask(&text, &none)
        })
        .contains("quote")
    );
    let cue = reel(json!({ "subtitles": [{ "start": 0, "end": 1000, "text": "Hi" }] }));
    assert!(
        says(Ask {
            subtitles: true,
            font: "/it's.ttf",
            ..ask(&cue, &none)
        })
        .contains("quote")
    );
}

#[test]
fn a_video_is_named_after_its_reel() {
    let job = |title: &str, format: &str| Job {
        title: title.into(),
        format: format.into(),
        version_number: 3,
        ..Job::default()
    };
    assert_eq!(file_name(&job("Spring sale", "mp4")), "Spring sale v3.mp4");
    assert_eq!(
        file_name(&job(" a/b:c*?\"<>|\u{7}  d ", "webm")),
        "a b c d v3.webm"
    );
    assert_eq!(file_name(&job("  ", "mp4")), "Reel v3.mp4");
    assert_eq!(file_name(&job(&"x".repeat(100), "mp4")).len(), 80 + 7);
}

// ---- Whole jobs against stand-ins for Marketing and Uploads ----

#[derive(Default)]
struct Stand {
    job: Mutex<Value>,
    files: Mutex<HashMap<String, Vec<u8>>>,
    /// Uploads: refuse to start (a status and why), or answer without an id; refuse parts.
    refuse_start: Mutex<Option<(u16, String)>>,
    blank_start: Mutex<bool>,
    refuse_part: Mutex<bool>,
    size: Mutex<usize>,
    parts: Mutex<Vec<Vec<u8>>>,
    names: Mutex<Vec<String>>,
}

fn signed(h: &HeaderMap) -> bool {
    let has = |k: &str, v: &str| h.get(k).and_then(|x| x.to_str().ok()) == Some(v);
    has("authorization", &format!("Bearer {TOKEN}"))
        && has("x-internal-service", "reel-render")
        && has("x-internal-actor", "asha@acme.com")
}

type S = State<Arc<Stand>>;
type Answer = (StatusCode, Json<Value>);

fn no(status: u16, why: &str) -> Answer {
    (
        StatusCode::from_u16(status).unwrap(),
        Json(json!({ "error": why })),
    )
}

async fn job_route(State(s): S, h: HeaderMap, P((org, id)): P<(String, String)>) -> Answer {
    if !signed(&h) {
        return no(401, "This internal call is not allowed.");
    }
    if org != "acme" || id != "j1" {
        return no(404, "j9 is no export of acme.");
    }
    (StatusCode::OK, Json(s.job.lock().unwrap().clone()))
}

async fn media_route(State(s): S, h: HeaderMap, P(name): P<String>) -> Result<Vec<u8>, StatusCode> {
    if !signed(&h) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    s.files
        .lock()
        .unwrap()
        .get(&name)
        .cloned()
        .ok_or(StatusCode::NOT_FOUND)
}

async fn start_route(State(s): S, h: HeaderMap, body: String) -> Answer {
    let b: Value = serde_json::from_str(&body).unwrap();
    assert!(signed(&h) && h.get("x-portal-request").is_some());
    assert_eq!(b["visibility"], "team");
    if let Some((status, why)) = s.refuse_start.lock().unwrap().clone() {
        return no(status, &why);
    }
    if *s.blank_start.lock().unwrap() {
        return (StatusCode::CREATED, Json(json!({})));
    }
    let size = usize::try_from(b["size"].as_u64().unwrap()).unwrap();
    *s.size.lock().unwrap() = size;
    s.names
        .lock()
        .unwrap()
        .push(b["name"].as_str().unwrap().to_owned());
    s.parts.lock().unwrap().clear();
    (
        StatusCode::CREATED,
        Json(json!({ "id": "u1", "partSize": 4096, "parts": size.div_ceil(4096) })),
    )
}

async fn part_route(
    State(s): S,
    P((_, _, n)): P<(String, String, usize)>,
    bytes: Bytes,
) -> StatusCode {
    if *s.refuse_part.lock().unwrap() {
        return StatusCode::BAD_REQUEST;
    }
    let mut parts = s.parts.lock().unwrap();
    assert_eq!(parts.len(), n, "parts come in order");
    parts.push(bytes.to_vec());
    StatusCode::NO_CONTENT
}

async fn finish_route(State(s): S) -> Answer {
    let got: usize = s.parts.lock().unwrap().iter().map(Vec::len).sum();
    assert_eq!(got, *s.size.lock().unwrap());
    (StatusCode::OK, Json(json!({ "id": "f1", "name": "x" })))
}

/// Marketing and Uploads on one port: `/p/marketing/...` and `/p/uploads/...`.
async fn stand() -> (Arc<Stand>, String) {
    let s = Arc::new(Stand::default());
    let up = "/p/uploads/api/o/{org}/library/uploads";
    let app = Router::new()
        .route(
            "/p/marketing/api/internal/reel-exports/{org}/{id}",
            get(job_route),
        )
        .route("/p/uploads/media/{name}", get(media_route))
        .route(up, post(start_route))
        .route(&format!("{up}/{{id}}/parts/{{n}}"), put(part_route))
        .route(&format!("{up}/{{id}}/finish"), post(finish_route))
        .with_state(s.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (s, format!("http://{at}/p/{{id}}"))
}

#[derive(Default)]
struct Heard(Mutex<Vec<Update>>, bool);

impl Tell for Heard {
    fn tell<'a>(&'a self, org: &'a str, u: Update) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            assert_eq!(org, "acme");
            if self.1 {
                return Err("the bus is down".into());
            }
            self.0.lock().unwrap().push(u);
            Ok(())
        })
    }
}

impl Heard {
    fn statuses(&self) -> Vec<(String, i64)> {
        let all = self.0.lock().unwrap();
        all.iter().map(|u| (u.status.clone(), u.progress)).collect()
    }

    fn last(&self) -> Update {
        self.0.lock().unwrap().last().cloned().unwrap()
    }
}

fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!(
        "reel-render-test-{}",
        uuid::Uuid::new_v4().simple()
    ))
}

fn font() -> String {
    [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "C:/Windows/Fonts/arial.ttf",
    ]
    .into_iter()
    .find(|f| Path::new(f).exists())
    .unwrap_or(FONT)
    .to_owned()
}

fn renderer(private: &str) -> Renderer {
    let places = Places::new("https://{id}.example.test", private).unwrap();
    Renderer {
        platform: Platform::new(places, TOKEN),
        ffmpeg: "ffmpeg".into(),
        ffprobe: "ffprobe".into(),
        font: font(),
        work: work_dir(),
        threads: 2,
        limit: Duration::from_secs(120),
    }
}

fn job(timeline: &Value, more: &Value) -> Value {
    let mut j = json!({ "id": "j1", "title": "Spring sale", "format": "mp4", "resolution": "720p", "aspect": "9:16",
        "status": "queued", "subtitles": true, "versionNumber": 2, "timeline": timeline.to_string() });
    for (k, v) in more.as_object().unwrap() {
        j[k] = v.clone();
    }
    j
}

fn clip(id: &str, kind: &str, start: i64, duration: i64, url: &str) -> Value {
    json!({ "id": id, "kind": kind, "start": start, "duration": duration, "volume": 1.0, "source": { "url": url } })
}

fn ffmpeg_here() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Makes a small media file with FFmpeg from its test sources.
fn make(args: &[&str], name: &str) -> Vec<u8> {
    let dir = work_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut all = vec!["-hide_banner", "-loglevel", "error", "-y"];
    all.extend_from_slice(args);
    let out = std::process::Command::new("ffmpeg")
        .args(&all)
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(dir);
    bytes
}

fn probe(bytes: &[u8], ext: &str) -> Value {
    let dir = work_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("made.{ext}"));
    std::fs::write(&path, bytes).unwrap();
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type,width,height",
            "-of",
            "json",
        ])
        .arg(&path)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
    serde_json::from_slice(&out.stdout).unwrap()
}

#[tokio::test]
async fn jobs_that_are_finished_or_unknown_make_no_video() {
    let (s, private) = stand().await;
    let r = renderer(&private);
    *s.job.lock().unwrap() = job(&json!({}), &json!({ "status": "done" }));
    let heard = Heard::default();
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(heard.statuses().is_empty(), "a finished job is left alone");
    r.handle("acme", "j9", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert_eq!(
        heard.last().error,
        "Reading the export job (404): j9 is no export of acme."
    );
    r.handle("acme", "j1", "eve@else.com", &heard)
        .await
        .unwrap();
    assert!(heard.last().error.contains("(401)"));
    *s.job.lock().unwrap() = json!({ "id": 5 });
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(heard.last().error.starts_with("Reading the export job: "));
    let gone = renderer("http://127.0.0.1:1/p/{id}");
    gone.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(heard.last().error.starts_with("Reading the export job: "));
    let down = Heard(Mutex::default(), true);
    assert_eq!(
        r.handle("acme", "j1", "asha@acme.com", &down)
            .await
            .unwrap_err(),
        "the bus is down"
    );
}

#[tokio::test]
async fn media_comes_only_from_the_platform_and_within_limits() {
    let (s, private) = stand().await;
    let mut r = renderer(&private);
    let heard = Heard::default();
    let fails = |t: Value| {
        *s.job.lock().unwrap() = job(
            &json!({ "tracks": [{ "kind": "video", "clips": [t] }] }),
            &json!({}),
        );
    };
    fails(clip("v", "video", 0, 1000, "https://cdn.example.com/a.mp4"));
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert_eq!(
        heard.statuses(),
        [("rendering".into(), 0), ("failed".into(), 0)]
    );
    assert!(
        heard
            .last()
            .error
            .ends_with("put it in Uploads and use it from there.")
    );
    fails(clip(
        "v",
        "video",
        0,
        1000,
        "https://uploads.example.test/media/none.mp4",
    ));
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert_eq!(
        heard.last().error,
        "Fetching https://uploads.example.test/media/none.mp4 (404)"
    );
    s.files
        .lock()
        .unwrap()
        .insert("big.mp4".into(), vec![0; 3000]);
    r.platform.max_bytes = 1000;
    fails(clip(
        "v",
        "video",
        0,
        1000,
        "https://uploads.example.test/media/big.mp4",
    ));
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(
        heard.last().error.ends_with("is larger than 0 MB."),
        "{}",
        heard.last().error
    );
    *s.job.lock().unwrap() = job(&json!("not a timeline"), &json!({}));
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(
        heard
            .last()
            .error
            .starts_with("The timeline is not readable")
    );
    let blocked = work_dir();
    std::fs::write(&blocked, b"a file, not a folder").unwrap();
    r.work = blocked.join("inside");
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(
        heard
            .last()
            .error
            .starts_with("The work folder could not be made")
    );
    let _ = std::fs::remove_file(blocked);
    let path = Path::new("/no/such/folder/file");
    assert!(
        r.platform
            .fetch(
                "https://uploads.example.test/media/big.mp4",
                path,
                "asha@acme.com"
            )
            .await
            .is_err()
    );
    let gone = renderer("http://127.0.0.1:1/p/{id}");
    assert!(
        gone.platform
            .fetch("/x", path, "asha@acme.com")
            .await
            .unwrap_err()
            .starts_with("Fetching /x: ")
    );
}

#[tokio::test]
async fn without_ffmpeg_the_job_fails_with_the_reason() {
    let (s, private) = stand().await;
    let mut r = renderer(&private);
    r.ffmpeg = "no-such-ffmpeg-here".into();
    r.ffprobe = "no-such-ffprobe-here".into();
    let heard = Heard::default();
    let text = json!({ "kind": "text", "start": 0, "duration": 1000, "text": "Hi" });
    *s.job.lock().unwrap() = job(
        &json!({ "tracks": [{ "kind": "text", "clips": [text] }] }),
        &json!({}),
    );
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(
        heard
            .last()
            .error
            .starts_with("FFmpeg could not be started")
    );
    assert!(!r.has_sound(Path::new("/nothing")).await);
    *s.job.lock().unwrap() = job(&json!({ "tracks": [] }), &json!({}));
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert_eq!(
        heard.last().error,
        "The reel is empty: add a clip before exporting it."
    );
}

#[tokio::test]
async fn uploads_may_refuse_the_video() {
    let (s, private) = stand().await;
    let r = renderer(&private);
    let file = work_dir();
    std::fs::write(&file, vec![7u8; 10_000]).unwrap();
    let keep = || {
        r.platform
            .keep("acme", "asha@acme.com", "Reel v1.mp4", &file)
    };
    let url = keep().await.unwrap();
    assert_eq!(
        url,
        "https://uploads.example.test/api/o/acme/library/files/f1/content"
    );
    let sizes: Vec<usize> = s.parts.lock().unwrap().iter().map(Vec::len).collect();
    assert_eq!(sizes, [4096, 4096, 1808]);
    *s.refuse_part.lock().unwrap() = true;
    assert_eq!(
        keep().await.unwrap_err(),
        "Keeping the video in Uploads (400)"
    );
    *s.blank_start.lock().unwrap() = true;
    assert_eq!(
        keep().await.unwrap_err(),
        "Keeping the video in Uploads: Uploads did not start the upload."
    );
    *s.refuse_start.lock().unwrap() = Some((
        403,
        "asha@acme.com has no access to this organization in uploads.".into(),
    ));
    assert_eq!(
        keep().await.unwrap_err(),
        "Keeping the video in Uploads (403): asha@acme.com has no access to this organization in uploads."
    );
    let _ = std::fs::remove_file(&file);
    assert!(
        keep()
            .await
            .unwrap_err()
            .starts_with("Keeping the video in Uploads: ")
    );
    let gone = renderer("http://127.0.0.1:1/p/{id}");
    std::fs::write(&file, b"x").unwrap();
    assert!(
        gone.platform
            .keep("acme", "asha@acme.com", "a", &file)
            .await
            .unwrap_err()
            .starts_with("Keeping the video in Uploads: ")
    );
    let _ = std::fs::remove_file(&file);
}

#[tokio::test]
async fn a_reel_becomes_a_video_in_uploads() {
    if !ffmpeg_here() {
        eprintln!("FFmpeg is not on the PATH: skipping the render");
        return;
    }
    let (s, private) = stand().await;
    {
        let mut files = s.files.lock().unwrap();
        files.insert(
            "talk".into(),
            make(
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc=size=320x240:rate=25",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440",
                    "-t",
                    "2",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-shortest",
                ],
                "talk.mp4",
            ),
        );
        files.insert(
            "quiet".into(),
            make(
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=160x120:rate=25",
                    "-t",
                    "1",
                    "-an",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                ],
                "quiet.mp4",
            ),
        );
        files.insert(
            "still".into(),
            make(
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=blue:s=200x100",
                    "-frames:v",
                    "1",
                ],
                "still.png",
            ),
        );
        files.insert(
            "tune".into(),
            make(
                &["-f", "lavfi", "-i", "sine=frequency=220", "-t", "3"],
                "tune.wav",
            ),
        );
    }
    let media = |n: &str| format!("https://uploads.example.test/media/{n}");
    let mut talk = clip("c1", "video", 0, 1500, &media("talk"));
    talk["trim"] = json!(500);
    let timeline = json!({
        "tracks": [
            { "kind": "video", "clips": [talk, clip("c2", "image", 1500, 1000, &media("still")),
                clip("c3", "video", 2500, 500, &media("quiet")), clip("c4", "video", 2500, 500, &media("talk"))] },
            { "kind": "audio", "clips": [clip("c5", "audio", 0, 3000, &media("tune"))] },
            { "kind": "text", "clips": [{ "id": "c6", "kind": "text", "start": 0, "duration": 2000, "text": "Hello: it's 50% off, {now}", "x": 50.0, "y": 30.0, "size": 72.0, "color": "#ffcc00" }] }
        ],
        "subtitles": [{ "start": 0, "end": 1500, "text": "First words" }, { "start": 1500, "end": 3000, "text": "Then more" }],
    });
    *s.job.lock().unwrap() = job(&timeline, &json!({}));
    let r = renderer(&private);
    let heard = Heard::default();
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    let last = heard.last();
    assert_eq!(
        (last.status.as_str(), last.error.as_str()),
        ("done", ""),
        "{:?}",
        heard.statuses()
    );
    assert_eq!(
        last.file_url,
        "https://uploads.example.test/api/o/acme/library/files/f1/content"
    );
    let steps = heard.statuses();
    assert_eq!(
        steps[..2],
        [("rendering".into(), 0), ("rendering".into(), 10)]
    );
    assert!(steps.contains(&("rendering".into(), 95)));
    assert!(steps.windows(2).all(|w| w[0].1 <= w[1].1), "{steps:?}");
    assert_eq!(*s.names.lock().unwrap(), ["Spring sale v2.mp4"]);
    let bytes: Vec<u8> = s.parts.lock().unwrap().concat();
    let info = probe(&bytes, "mp4");
    let seconds: f64 = info["format"]["duration"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((2.9..3.2).contains(&seconds), "{info}");
    let video = info["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["codec_type"] == "video")
        .unwrap();
    assert_eq!(
        (video["width"].clone(), video["height"].clone()),
        (json!(720), json!(1280))
    );
    assert!(
        info["streams"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["codec_type"] == "audio")
    );
    assert!(
        std::fs::read_dir(&r.work).unwrap().next().is_none(),
        "the work folder is cleaned"
    );

    // A wide webm without media; then media that is not a video.
    let words = json!({ "tracks": [{ "kind": "text", "clips": [{ "id": "t", "kind": "text", "start": 0, "duration": 1000, "text": "Wide" }] }] });
    *s.job.lock().unwrap() = job(
        &words,
        &json!({ "format": "webm", "aspect": "16:9", "status": "rendering" }),
    );
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert_eq!(heard.last().status, "done", "{:?}", heard.last());
    let info = probe(&s.parts.lock().unwrap().concat(), "webm");
    assert!(
        info["streams"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["width"] == 1280)
    );
    s.files
        .lock()
        .unwrap()
        .insert("junk".into(), b"not a video at all".to_vec());
    let junk = clip("j", "video", 0, 1000, &media("junk"));
    *s.job.lock().unwrap() = job(
        &json!({ "tracks": [{ "kind": "video", "clips": [junk] }] }),
        &json!({}),
    );
    r.handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert!(
        heard
            .last()
            .error
            .starts_with("FFmpeg could not make the video: "),
        "{:?}",
        heard.last()
    );
}

#[tokio::test]
async fn a_sound_is_found_in_a_video_only_when_it_has_one() {
    if !ffmpeg_here() {
        eprintln!("FFmpeg is not on the PATH: skipping");
        return;
    }
    let r = renderer("http://127.0.0.1:1/p/{id}");
    let dir = work_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let (talk, quiet) = (dir.join("talk"), dir.join("quiet"));
    std::fs::write(
        &talk,
        make(&["-f", "lavfi", "-i", "sine", "-t", "1"], "talk.wav"),
    )
    .unwrap();
    std::fs::write(
        &quiet,
        make(
            &["-f", "lavfi", "-i", "color=c=red:s=16x16", "-frames:v", "1"],
            "q.png",
        ),
    )
    .unwrap();
    assert!(r.has_sound(&talk).await);
    assert!(!r.has_sound(&quiet).await);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn too_little_time_stops_ffmpeg() {
    if !ffmpeg_here() {
        return;
    }
    let (s, private) = stand().await;
    let words = json!({ "tracks": [{ "kind": "text", "clips": [{ "id": "t", "kind": "text", "start": 0, "duration": 1000, "text": "Hi" }] }] });
    *s.job.lock().unwrap() = job(&words, &json!({}));
    let heard = Heard::default();
    let mut hurried = renderer(&private);
    hurried.limit = Duration::from_millis(1);
    hurried
        .handle("acme", "j1", "asha@acme.com", &heard)
        .await
        .unwrap();
    assert_eq!(heard.last().error, "Making the video took too long.");
}
