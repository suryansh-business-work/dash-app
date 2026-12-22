//! The voiceover of a reel: its script, and the subtitles that follow the script's own timing. No speech provider is
//! connected to Integrations for reading a script aloud yet, so the voice itself is a recording somebody puts on the
//! audio track; the words and their timing are made here.

use super::timeline::{Cue, Timeline};

/// How many characters a subtitle holds: two lines of 42.
pub const CUE_CHARS: usize = 84;
/// The pause after a sentence, in milliseconds.
const PAUSE: i64 = 250;
const SHORTEST: i64 = 800;

fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

/// Cuts a script into pieces that fit a subtitle, at the end of a sentence where it can.
fn pieces(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut now = String::new();
    for w in words(script) {
        let join = if now.is_empty() { 0 } else { 1 };
        if !now.is_empty() && now.chars().count() + join + w.chars().count() > CUE_CHARS {
            out.push(std::mem::take(&mut now));
        }
        if !now.is_empty() {
            now.push(' ');
        }
        now.push_str(w);
        if w.ends_with(['.', '!', '?']) {
            out.push(std::mem::take(&mut now));
        }
    }
    if !now.is_empty() {
        out.push(now);
    }
    out
}

/// The subtitles of a script read at `wpm` words a minute from `start`.
pub fn cues(script: &str, start: i64, wpm: u32) -> Vec<Cue> {
    let mut at = start;
    let mut out = Vec::new();
    for text in pieces(script) {
        let n = words(&text).len() as i64;
        let ms = (n * 60_000 / i64::from(wpm.max(1))).max(SHORTEST);
        out.push(Cue {
            start: at,
            end: at + ms,
            text: text.clone(),
        });
        at += ms
            + if text.ends_with(['.', '!', '?']) {
                PAUSE
            } else {
                0
            };
    }
    out
}

/// The subtitles of what is said in one scene, spread over the time the scene lasts.
pub fn spread(text: &str, start: i64, end: i64) -> Vec<Cue> {
    let parts = pieces(text);
    let all: usize = parts.iter().map(|p| p.chars().count()).sum();
    let span = (end - start).max(0);
    let mut at = start;
    let mut done = 0usize;
    let mut out = Vec::new();
    for p in parts {
        done += p.chars().count();
        let to = start + span * done as i64 / all.max(1) as i64;
        out.push(Cue {
            start: at,
            end: to.max(at),
            text: p,
        });
        at = to;
    }
    out
}

/// Writes a script on the timeline and makes its subtitles; what was written by hand before is replaced.
pub fn write(t: &mut Timeline, script: &str, wpm: Option<u32>) {
    t.voice.script = script.trim().to_owned();
    if let Some(w) = wpm {
        t.voice.wpm = w;
    }
    t.subtitles = cues(&t.voice.script, 0, t.voice.wpm.clamp(60, 260));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_becomes_subtitles_that_follow_its_timing() {
        assert!(cues("  ", 0, 150).is_empty());
        let c = cues("Hello there. Welcome to the shop", 1000, 120);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].text, "Hello there.");
        // Two words at 120 a minute is a second, which is more than the shortest.
        assert_eq!((c[0].start, c[0].end), (1000, 2000));
        assert_eq!(c[1].start, 2250);
        // One word is at least as long as the shortest.
        assert_eq!(cues("Hi", 0, 600)[0].end, SHORTEST);
        assert_eq!(cues("Hi", 0, 0)[0].end, 60_000);
        let long = "word ".repeat(40);
        let c = cues(&long, 0, 150);
        assert!(c.len() > 1 && c.iter().all(|c| c.text.chars().count() <= CUE_CHARS));
        assert_eq!(c[1].start, c[0].end);
    }

    #[test]
    fn a_scene_spreads_its_words_over_its_time() {
        let c = spread("One. Two three", 1000, 3000);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].start, c.last().unwrap().end), (1000, 3000));
        assert_eq!(c[0].end, c[1].start);
        assert!(spread("", 0, 1000).is_empty());
        let backwards = spread("Late", 500, 100);
        assert_eq!((backwards[0].start, backwards[0].end), (500, 500));
    }

    #[test]
    fn writing_a_script_replaces_the_subtitles() {
        let mut t = Timeline::blank("9:16");
        t.subtitles = vec![Cue::default()];
        write(&mut t, " Say it. ", Some(30));
        assert_eq!((t.voice.script.as_str(), t.voice.wpm), ("Say it.", 30));
        assert_eq!(t.subtitles.len(), 1);
        assert_eq!(t.subtitles[0].end, 2 * 60_000 / 60);
        write(&mut t, "", None);
        assert!(t.subtitles.is_empty());
    }
}
