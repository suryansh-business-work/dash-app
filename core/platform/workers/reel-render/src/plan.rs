//! A reel's timeline as one FFmpeg command: every clip with media is an input, trimmed and placed on the reel's clock;
//! the picture is a black frame of the asked shape and size with the video tracks laid over it in their order, texts
//! drawn where they were put, and the subtitles burnt in at the bottom when asked; the sound is every clip's sound at
//! its volume, mixed. Nothing here touches a file or runs a program: [`build`] only says what to run and which text
//! files to write first (texts go through files, so no word of a reel is ever read as a filter option).

use crate::timeline::{Line, Piece, Reel};
use std::collections::HashMap;
use std::fmt::Write as _;

pub const FPS: u32 = 30;
/// Sound is mixed at this rate.
const RATE: u32 = 48_000;
/// Subtitles: their height and where their middle is, as parts of the picture's width and height.
const SUB_SIZE: f64 = 0.045;
const SUB_Y: f64 = 0.82;

/// A clip's media, downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Local {
    pub path: String,
    /// Whether the file has a sound stream (a video may have none).
    pub audio: bool,
}

/// What to make.
pub struct Ask<'a> {
    pub reel: &'a Reel,
    /// 9:16, 1:1, 4:5 or 16:9.
    pub aspect: &'a str,
    /// 720p or 1080p: the short side of the picture.
    pub resolution: &'a str,
    /// mp4 or webm.
    pub format: &'a str,
    pub subtitles: bool,
    /// A TrueType font for texts and subtitles.
    pub font: &'a str,
    /// The downloaded media, by clip id.
    pub media: &'a HashMap<String, Local>,
    /// Where the text files go.
    pub dir: &'a str,
    pub out: &'a str,
    pub threads: u32,
}

/// The command, and the text files to write before it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub args: Vec<String>,
    pub texts: Vec<(String, String)>,
    pub length_ms: i64,
    pub width: u32,
    pub height: u32,
}

/// Width and height of a picture of `aspect` whose short side is the resolution's, both even.
pub fn frame(aspect: &str, resolution: &str) -> Result<(u32, u32), String> {
    let short: u32 = match resolution {
        "720p" => 720,
        "1080p" => 1080,
        other => return Err(format!("\"{other}\" is not a size: pick 720p or 1080p.")),
    };
    let (a, b) = match aspect {
        "9:16" => (9, 16),
        "1:1" => (1, 1),
        "4:5" => (4, 5),
        "16:9" => (16, 9),
        other => return Err(format!("\"{other}\" is not a shape a reel has.")),
    };
    let long = |n: u32, d: u32| (short * n / d).div_ceil(2) * 2;
    Ok(if a >= b {
        (long(a, b), short)
    } else {
        (short, long(b, a))
    })
}

fn codecs(format: &str) -> Result<&'static [&'static str], String> {
    match format {
        "mp4" => Ok(&[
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
        ]),
        "webm" => Ok(&[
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
        ]),
        other => Err(format!("\"{other}\" is not a format: pick mp4 or webm.")),
    }
}

/// Milliseconds as seconds, the way FFmpeg reads them.
pub fn secs(ms: i64) -> String {
    let ms = ms.max(0);
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

/// A path as a filter option: forward slashes, `:` escaped for the option parser, quoted for the graph parser.
pub fn quoted(path: &str) -> Result<String, String> {
    if path.contains('\'') {
        return Err(format!("A working path may not hold a quote: {path}"));
    }
    Ok(format!("'{}'", path.replace('\\', "/").replace(':', "\\:")))
}

/// `#rrggbb` as FFmpeg's colour; anything else is white.
fn colour(c: &str) -> String {
    let hex = c.strip_prefix('#').unwrap_or_default();
    if hex.len() == 6 && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        format!("0x{}", hex.to_ascii_lowercase())
    } else {
        "white".into()
    }
}

/// Words in lines of at most `max` characters; a longer word is cut. The text's own line breaks stay.
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let mut word: Vec<char> = word.chars().collect();
            while word.len() > max {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                lines.push(word.drain(..max).collect());
            }
            let word: String = word.into_iter().collect();
            if word.is_empty() {
                continue;
            }
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > max {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&word);
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// One text on the picture, a drawtext per line so each line is centred on its own.
struct Words<'a> {
    text: &'a str,
    /// Its middle, as parts of the width and height.
    x: f64,
    y: f64,
    size: f64,
    colour: String,
    /// Subtitles sit on a dark box; texts have a dark edge.
    boxed: bool,
    start: i64,
    end: i64,
}

struct Builder<'a> {
    ask: &'a Ask<'a>,
    width: u32,
    height: u32,
    inputs: Vec<String>,
    graph: Vec<String>,
    texts: Vec<(String, String)>,
    sounds: Vec<String>,
    picture: String,
    count: usize,
}

impl Builder<'_> {
    fn input(&mut self, args: &[String]) -> usize {
        self.inputs.extend_from_slice(args);
        self.count += 1;
        self.count - 1
    }

    fn local(&self, c: &Piece) -> Result<&Local, String> {
        self.ask
            .media
            .get(&c.id)
            .ok_or_else(|| format!("The media of clip {} was not fetched.", c.id))
    }

    fn picture(&mut self, c: &Piece) -> Result<(), String> {
        let local = self.local(c)?.clone();
        let (dur, start) = (secs(c.duration), secs(c.start));
        // A picture is one frame, whatever its file is called: it is repeated for as long as the clip lasts.
        let (args, still) = if c.kind == "image" {
            (
                Vec::new(),
                format!("loop=loop=-1:size=1:start=0,setpts=N/{FPS}/TB,trim=duration={dur},"),
            )
        } else {
            (
                vec!["-ss".into(), secs(c.trim), "-t".into(), dur],
                String::new(),
            )
        };
        let n = self.input(&[args, vec!["-i".into(), local.path.clone()]].concat());
        let (w, h) = (self.width, self.height);
        self.graph.push(format!(
            "[{n}:v]{still}scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1,fps={FPS},format=yuv420p,setpts=PTS-STARTPTS+{start}/TB[v{n}]"
        ));
        let under = std::mem::replace(&mut self.picture, format!("o{n}"));
        self.graph.push(format!(
            "[{under}][v{n}]overlay=eof_action=pass:enable='between(t,{start},{})'[o{n}]",
            secs(c.end())
        ));
        if c.kind == "video" && local.audio {
            self.sound(n, c);
        }
        Ok(())
    }

    fn sound(&mut self, n: usize, c: &Piece) {
        if c.volume.is_nan() || c.volume <= 0.0 {
            return;
        }
        let delay = c.start.max(0);
        self.graph.push(format!(
            "[{n}:a]asetpts=PTS-STARTPTS,volume={:.2},aformat=sample_rates={RATE}:channel_layouts=stereo,adelay={delay}:all=1[a{n}]",
            c.volume.min(1.0)
        ));
        self.sounds.push(format!("a{n}"));
    }

    fn audio(&mut self, c: &Piece) -> Result<(), String> {
        let local = self.local(c)?.clone();
        if c.volume.is_nan() || c.volume <= 0.0 || !local.audio {
            return Ok(());
        }
        let n = self.input(&[
            "-ss".into(),
            secs(c.trim),
            "-t".into(),
            secs(c.duration),
            "-i".into(),
            local.path,
        ]);
        self.sound(n, c);
        Ok(())
    }

    fn words(&mut self, w: &Words<'_>) -> Result<(), String> {
        let size = (w.size * f64::from(self.width) / 1080.0).max(8.0);
        let per_line = ((f64::from(self.width) * 0.9) / (size * 0.55))
            .floor()
            .max(4.0);
        let lines = wrap(w.text, per_line as usize);
        let step = size * 1.25;
        let top = w.y * f64::from(self.height) - step * lines.len() as f64 / 2.0;
        let font = quoted(self.ask.font)?;
        let look = if w.boxed {
            format!("box=1:boxcolor=black@0.55:boxborderw={:.0}", size / 4.0)
        } else {
            format!(
                "borderw={:.0}:bordercolor=black@0.6",
                (size / 18.0).max(2.0)
            )
        };
        for (i, line) in lines.iter().enumerate() {
            let file = format!(
                "{}/text-{}.txt",
                self.ask.dir.trim_end_matches(['/', '\\']),
                self.texts.len()
            );
            let middle = top + step * i as f64 + step / 2.0;
            let under = std::mem::replace(&mut self.picture, format!("w{}", self.texts.len()));
            let mut f = format!(
                "[{under}]drawtext=fontfile={font}:textfile={}:expansion=none:fontsize={size:.0}:fontcolor={}:{look}",
                quoted(&file)?,
                w.colour
            );
            let _ = write!(
                f,
                ":x={:.1}-text_w/2:y={middle:.1}-text_h/2:enable='between(t,{},{})'[{}]",
                w.x * f64::from(self.width),
                secs(w.start),
                secs(w.end),
                self.picture
            );
            self.graph.push(f);
            self.texts.push((file, line.clone()));
        }
        Ok(())
    }

    fn text(&mut self, c: &Piece) -> Result<(), String> {
        let at = |v: f64, or: f64| {
            if v.is_finite() {
                v.clamp(0.0, 100.0) / 100.0
            } else {
                or
            }
        };
        let size = if c.size.is_finite() && c.size > 0.0 {
            c.size
        } else {
            56.0
        };
        self.words(&Words {
            text: &c.text,
            x: at(c.x, 0.5),
            y: at(c.y, 0.8),
            size,
            colour: colour(&c.color),
            boxed: false,
            start: c.start,
            end: c.end(),
        })
    }

    fn subtitle(&mut self, l: &Line) -> Result<(), String> {
        if l.end <= l.start {
            return Ok(());
        }
        self.words(&Words {
            text: &l.text,
            x: 0.5,
            y: SUB_Y,
            size: SUB_SIZE * 1080.0,
            colour: "white".into(),
            boxed: true,
            start: l.start,
            end: l.end,
        })
    }

    fn mix(&mut self, total: &str) {
        let tail = format!("aresample={RATE},apad,atrim=0:{total}[aout]");
        let line = match self.sounds.len() {
            0 => format!("anullsrc=r={RATE}:cl=stereo,atrim=0:{total}[aout]"),
            1 => format!("[{}]{tail}", self.sounds[0]),
            n => {
                let ins: String = self.sounds.iter().map(|s| format!("[{s}]")).collect();
                format!("{ins}amix=inputs={n}:duration=longest:normalize=0,{tail}")
            }
        };
        self.graph.push(line);
    }
}

/// The FFmpeg command for a reel.
pub fn build(ask: &Ask<'_>) -> Result<Plan, String> {
    let (width, height) = frame(ask.aspect, ask.resolution)?;
    let codecs = codecs(ask.format)?;
    let length_ms = ask.reel.length();
    if length_ms <= 0 {
        return Err("The reel is empty: add a clip before exporting it.".into());
    }
    let total = secs(length_ms);
    let mut b = Builder {
        ask,
        width,
        height,
        inputs: Vec::new(),
        graph: vec![format!(
            "color=c=black:s={width}x{height}:r={FPS}:d={total},format=yuv420p[base]"
        )],
        texts: Vec::new(),
        sounds: Vec::new(),
        picture: "base".into(),
        count: 0,
    };
    for lane in &ask.reel.tracks {
        for c in lane.clips.iter().filter(|c| c.duration > 0) {
            match (lane.kind.as_str(), c.kind.as_str()) {
                ("video", "video" | "image") if c.url().is_some() => b.picture(c)?,
                ("audio", "audio") if c.url().is_some() => b.audio(c)?,
                ("text", "text") if !c.text.trim().is_empty() => b.text(c)?,
                _ => {}
            }
        }
    }
    if ask.subtitles {
        for l in ask
            .reel
            .subtitles
            .iter()
            .filter(|l| !l.text.trim().is_empty())
        {
            b.subtitle(l)?;
        }
    }
    b.mix(&total);
    b.graph.push(format!("[{}]null[vout]", b.picture));
    let mut args: Vec<String> = [
        "-hide_banner",
        "-nostdin",
        "-y",
        "-loglevel",
        "error",
        "-progress",
        "pipe:1",
        "-nostats",
    ]
    .map(str::to_owned)
    .to_vec();
    args.append(&mut b.inputs);
    args.extend(["-filter_complex".into(), b.graph.join(";")]);
    args.extend(["-map", "[vout]", "-map", "[aout]"].map(str::to_owned));
    args.extend(codecs.iter().map(|s| (*s).to_owned()));
    args.extend([
        "-r".into(),
        FPS.to_string(),
        "-threads".into(),
        ask.threads.max(1).to_string(),
        "-t".into(),
        total,
        ask.out.to_owned(),
    ]);
    Ok(Plan {
        args,
        texts: b.texts,
        length_ms,
        width,
        height,
    })
}

/// How far FFmpeg is, in percent, from a line of its `-progress` output; `None` for every other line.
pub fn progress(line: &str, length_ms: i64) -> Option<i64> {
    let (key, value) = line.trim().split_once('=')?;
    if key != "out_time_us" && key != "out_time_ms" {
        return None;
    }
    let us: i64 = value.trim().parse().ok()?;
    Some((us / 1000 * 100 / length_ms.max(1)).clamp(0, 100))
}
