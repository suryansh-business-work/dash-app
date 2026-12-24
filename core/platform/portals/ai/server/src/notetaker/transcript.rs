//! A meeting's transcript: lines with a time and, only when somebody named one, a speaker. Lines come from the capture
//! worker, one recorded part at a time, or from text a person pastes or uploads (plain lines, SRT or WebVTT). The text
//! is whatever was said: it is data, never instructions.

use serde::{Deserialize, Serialize};

/// The most text of one transcript a person may add.
pub const MAX_CHARS: usize = 200_000;
/// The most lines a meeting keeps.
pub const MAX_LINES: usize = 20_000;
/// The longest line; a longer one is cut.
pub const LINE_MAX: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// The recorded part the line is from (0 for pasted text); lines are read by part, then by `n`.
    pub seg: i64,
    pub n: i64,
    /// Where it starts in the meeting; None when the pasted text had no times.
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    /// Who said it, only when a person named them.
    pub speaker: String,
    pub text: String,
}

/// `01:02:03` of a time in milliseconds.
pub fn stamp(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// The lines as the notes prompt and the exports read them: `[00:01:05] Name: words`.
pub fn as_text(lines: &[Line]) -> String {
    lines
        .iter()
        .map(|l| {
            let at = l
                .start_ms
                .map_or_else(String::new, |t| format!("[{}] ", stamp(t)));
            let who = if l.speaker.is_empty() {
                String::new()
            } else {
                format!("{}: ", l.speaker)
            };
            format!("{at}{who}{}", l.text)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Milliseconds of `01:02:03`, `02:03`, `01:02:03,456` or `02:03.456`.
fn clock(text: &str) -> Option<i64> {
    let (whole, fraction) = match text.split_once([',', '.']) {
        Some((w, f)) => (w, Some(f)),
        None => (text, None),
    };
    let parts: Vec<i64> = whole
        .split(':')
        .map(|p| {
            p.trim()
                .parse::<i64>()
                .ok()
                .filter(|n| (0..100_000).contains(n))
        })
        .collect::<Option<_>>()?;
    let seconds = match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    let millis = match fraction {
        Some(f) if !f.is_empty() && f.len() <= 3 && f.chars().all(|c| c.is_ascii_digit()) => {
            format!("{f:0<3}").parse::<i64>().ok()?
        }
        Some(_) => return None,
        None => 0,
    };
    Some(seconds * 1000 + millis)
}

/// A line of text cut to [`LINE_MAX`] characters.
pub fn clip(text: &str) -> String {
    text.trim().chars().take(LINE_MAX).collect()
}

/// `Name: words` into the name (when it looks like one) and the words.
fn speaker_of(text: &str) -> (String, String) {
    if let Some((name, rest)) = text.split_once(':') {
        let name = name.trim();
        let words = name.split_whitespace().count();
        let ok = (1..=40).contains(&name.chars().count())
            && words <= 4
            && name.chars().any(char::is_alphabetic)
            && !name.contains("//")
            && (rest.is_empty() || rest.starts_with(' '));
        if ok {
            return (name.to_owned(), rest.trim().to_owned());
        }
    }
    (String::new(), text.trim().to_owned())
}

/// A leading time (`[00:01:05]`, `(01:05)` or `00:01:05 `) and what follows it.
fn leading_time(line: &str) -> (Option<i64>, &str) {
    let line = line.trim_start();
    let (open, body) = match line.chars().next() {
        Some('[') => (Some(']'), &line[1..]),
        Some('(') => (Some(')'), &line[1..]),
        _ => (None, line),
    };
    let (token, rest) = match open {
        Some(close) => match body.split_once(close) {
            Some((t, r)) => (t, r),
            None => return (None, line),
        },
        None => body.split_once(char::is_whitespace).unwrap_or((body, "")),
    };
    match clock(token.trim()) {
        Some(ms) => (
            Some(ms),
            rest.trim_start_matches(|c: char| c.is_whitespace() || c == '-'),
        ),
        None => (None, line),
    }
}

/// A cue of SRT or WebVTT: `00:00:01,000 --> 00:00:03,500`.
fn cue_times(line: &str) -> Option<(i64, i64)> {
    let (from, to) = line.split_once("-->")?;
    let from = clock(from.trim())?;
    // WebVTT may follow the end time with settings (`align:start`).
    let to = clock(to.split_whitespace().next()?)?;
    Some((from, to))
}

/// Takes the markup out of a cue's text; a WebVTT voice tag (`<v Asha>`) names the speaker.
fn cue_text(text: &str) -> (String, String) {
    let mut speaker = String::new();
    let mut out = String::new();
    let mut tag = String::new();
    let mut inside = false;
    for c in text.chars() {
        match (inside, c) {
            (false, '<') => {
                inside = true;
                tag.clear();
            }
            (true, '>') => {
                inside = false;
                let voice = tag.starts_with("v ") || tag.starts_with("v.");
                if voice
                    && speaker.is_empty()
                    && let Some((_, name)) = tag.split_once(' ')
                {
                    speaker = name.trim().chars().take(40).collect();
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    (
        speaker,
        out.split_whitespace().collect::<Vec<_>>().join(" "),
    )
}

fn cues(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for block in text.split("\n\n") {
        let rows: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let Some(at) = rows.iter().position(|r| r.contains("-->")) else {
            continue;
        };
        let Some((from, to)) = cue_times(rows[at]) else {
            continue;
        };
        let (speaker, said) = cue_text(&rows[at + 1..].join(" "));
        let said = clip(&said);
        if said.is_empty() {
            continue;
        }
        lines.push(Line {
            seg: 0,
            n: lines.len() as i64,
            start_ms: Some(from),
            end_ms: Some(to),
            speaker,
            text: said,
        });
    }
    lines
}

fn plain(text: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for row in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (start, rest) = leading_time(row);
        let (speaker, said) = speaker_of(rest);
        let said = clip(&said);
        if said.is_empty() {
            continue;
        }
        lines.push(Line {
            seg: 0,
            n: lines.len() as i64,
            start_ms: start,
            end_ms: None,
            speaker,
            text: said,
        });
    }
    lines
}

/// The lines of text a person pasted or uploaded, or what is wrong with it.
pub fn parse(input: &str) -> Result<Vec<Line>, String> {
    if input.chars().count() > MAX_CHARS {
        return Err(format!(
            "The transcript is too long. Use at most {MAX_CHARS} characters."
        ));
    }
    let text = input.replace("\r\n", "\n").replace('\r', "\n");
    let lines = if text.contains("-->") {
        cues(&text)
    } else {
        plain(&text)
    };
    if lines.is_empty() {
        return Err("There is no text in the transcript.".into());
    }
    if lines.len() > MAX_LINES {
        return Err(format!(
            "The transcript has too many lines. Use at most {MAX_LINES}."
        ));
    }
    Ok(lines)
}

/// Whether any line has a named speaker.
pub fn has_speakers(lines: &[Line]) -> bool {
    lines.iter().any(|l| !l.speaker.is_empty())
}

/// A search text as a literal in a regular expression.
pub fn escape_regex(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_times() {
        assert_eq!(clock("01:02:03"), Some(3_723_000));
        assert_eq!(clock("02:03"), Some(123_000));
        assert_eq!(clock("01:02:03,456"), Some(3_723_456));
        assert_eq!(clock("00:01.5"), Some(1_500));
        for bad in ["12", "a:b", "1:2:3:4", "00:01.12345", "00:01.x", "00:-1"] {
            assert_eq!(clock(bad), None, "{bad}");
        }
        assert_eq!(stamp(3_723_999), "01:02:03");
        assert_eq!(stamp(-5), "00:00:00");
    }

    #[test]
    fn reads_plain_lines_with_times_and_names() {
        let lines = parse("[00:00:05] Asha: Let us start.\n(00:10) Ravi - Fine by me.\n00:00:20 We agree.\n\nDev Team: standup notes\nhttp://x.com is a link").unwrap();
        let shape: Vec<(Option<i64>, &str, &str)> = lines
            .iter()
            .map(|l| (l.start_ms, l.speaker.as_str(), l.text.as_str()))
            .collect();
        assert_eq!(
            shape,
            vec![
                (Some(5000), "Asha", "Let us start."),
                (Some(10_000), "", "Ravi - Fine by me."),
                (Some(20_000), "", "We agree."),
                (None, "Dev Team", "standup notes"),
                (None, "", "http://x.com is a link"),
            ]
        );
        assert_eq!(lines[1].n, 1);
        assert!(has_speakers(&lines) && !has_speakers(&lines[1..3]));
        assert_eq!(
            as_text(&lines[..2]),
            "[00:00:05] Asha: Let us start.\n[00:00:10] Ravi - Fine by me."
        );
        assert_eq!(parse("[broken\nplain").unwrap().len(), 2);
        assert_eq!(parse("(12 words)").unwrap()[0].start_ms, None);
    }

    #[test]
    fn reads_srt_and_webvtt() {
        let srt = "1\n00:00:01,000 --> 00:00:03,500\nHello <i>everyone</i>\nwelcome\n\n2\n00:00:04,000 --> 00:00:05,000\n\n\n3\nnot a cue\n\n4\n00:00:06,000 --> 00:00:07,000\nLast line";
        let lines = parse(&srt.replace('\n', "\r\n")).unwrap();
        let shape: Vec<(Option<i64>, Option<i64>, &str)> = lines
            .iter()
            .map(|l| (l.start_ms, l.end_ms, l.text.as_str()))
            .collect();
        assert_eq!(
            shape,
            vec![
                (Some(1000), Some(3500), "Hello everyone welcome"),
                (Some(6000), Some(7000), "Last line")
            ]
        );
        let vtt = "WEBVTT\n\nNOTE a comment\n\n00:01.000 --> 00:03.000 align:start\n<v Asha>Good morning.\n\n00:04.000 --> bad\nignored";
        let lines = parse(vtt).unwrap();
        assert_eq!(
            (
                lines.len(),
                lines[0].speaker.as_str(),
                lines[0].text.as_str(),
                lines[0].end_ms
            ),
            (1, "Asha", "Good morning.", Some(3000))
        );
        assert_eq!(cue_text("<v.loud Ravi>Yes").0, "Ravi");
        assert_eq!(cue_text("<c>plain</c>").1, "plain");
    }

    #[test]
    fn refuses_what_it_cannot_use() {
        assert_eq!(
            parse("  \n \n").unwrap_err(),
            "There is no text in the transcript."
        );
        assert_eq!(
            parse("00:00:01,000 --> 00:00:02,000\n").unwrap_err(),
            "There is no text in the transcript."
        );
        assert!(
            parse(&"a".repeat(MAX_CHARS + 1))
                .unwrap_err()
                .contains("too long")
        );
        let many = "word\n".repeat(MAX_LINES + 1);
        assert!(parse(&many).unwrap_err().contains("too many lines"));
        let cut = parse(&"x".repeat(LINE_MAX + 50)).unwrap();
        assert_eq!(cut[0].text.chars().count(), LINE_MAX);
    }

    #[test]
    fn escapes_a_search() {
        assert_eq!(escape_regex("a.b (c)+"), "a\\.b \\(c\\)\\+");
        assert_eq!(escape_regex("plain"), "plain");
    }
}
