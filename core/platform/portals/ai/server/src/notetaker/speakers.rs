//! Who spoke in a meeting: every name on the transcript with how many lines, words and seconds it has, and renaming a
//! name for the whole meeting (the lines show the new name at once). Lines
//! with no name are counted apart: nobody is ever guessed.

use super::store;
use super::transcript::Line;
use crate::desk::{Desk, bad_field, clash};
use crate::util::text_or;
use portal_engine::error::ApiResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The longest name of a speaker.
pub const NAME_MAX: usize = 60;
/// A line with no end time counts up to the next line, but never longer than this.
const OPEN_MS: i64 = 30_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Speaker {
    pub name: String,
    pub lines: u64,
    pub words: u64,
    /// Time spoken, from the times of the lines.
    pub seconds: i64,
    /// Of all the time spoken by named speakers, in percent.
    pub share: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameInput {
    /// The name now on the transcript.
    pub from: String,
    /// The name it gets; a name that is already there joins the two.
    pub to: String,
}

/// How long one line was spoken, in milliseconds.
fn spoken(line: &Line, next: Option<&Line>) -> i64 {
    match (line.start_ms, line.end_ms) {
        (Some(from), Some(to)) if to > from => to - from,
        (Some(from), _) => next
            .and_then(|n| n.start_ms)
            .filter(|n| *n > from)
            .map_or(0, |n| (n - from).min(OPEN_MS)),
        _ => 0,
    }
}

fn count(words: &str) -> u64 {
    u64::try_from(words.split_whitespace().count()).unwrap_or(0)
}

/// The named speakers, the most spoken first, and the lines nobody named.
pub fn speakers_of(lines: &[Line]) -> (Vec<Speaker>, Speaker) {
    let mut by: Vec<(Speaker, i64)> = Vec::new();
    let mut unnamed = (Speaker::new(""), 0);
    for (i, l) in lines.iter().enumerate() {
        let ms = spoken(l, lines.get(i + 1));
        let slot = if l.speaker.is_empty() {
            &mut unnamed
        } else {
            match by.iter().position(|(s, _)| s.name == l.speaker) {
                Some(at) => &mut by[at],
                None => {
                    by.push((Speaker::new(&l.speaker), 0));
                    let last = by.len() - 1;
                    &mut by[last]
                }
            }
        };
        slot.0.lines += 1;
        slot.0.words += count(&l.text);
        slot.1 += ms;
    }
    let total: i64 = by.iter().map(|(_, ms)| ms).sum();
    let mut all: Vec<Speaker> = by
        .into_iter()
        .map(|(mut s, ms)| {
            s.seconds = (ms + 500) / 1000;
            s.share = if total > 0 {
                (ms * 100 + total / 2) / total
            } else {
                0
            };
            s
        })
        .collect();
    all.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then(b.lines.cmp(&a.lines))
            .then(a.name.cmp(&b.name))
    });
    unnamed.0.seconds = (unnamed.1 + 500) / 1000;
    (all, unnamed.0)
}

impl Speaker {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            lines: 0,
            words: 0,
            seconds: 0,
            share: 0,
        }
    }
}

impl Desk {
    /// Who spoke in the meeting.
    pub async fn read_speakers(&self) -> ApiResult<Value> {
        let m = self.meeting_readable().await?;
        self.speakers_json(&m.id, 0).await
    }

    async fn speakers_json(&self, meeting: &str, renamed: u64) -> ApiResult<Value> {
        let lines = store::all_lines(&self.records, &self.org, meeting).await?;
        let (named, unnamed) = speakers_of(&lines);
        Ok(json!({ "items": named, "unnamed": unnamed, "lines": lines.len(), "renamed": renamed }))
    }

    /// Gives a speaker another name on every line of the meeting.
    pub async fn rename_speaker(&self, input: &RenameInput) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        if !["completed", "failed", "cancelled"].contains(&text_or(&m.values, "status").as_str()) {
            return Err(clash(
                "The meeting is not over yet. Rename speakers once it is.",
            ));
        }
        let (from, to) = (input.from.trim(), input.to.trim());
        if from.is_empty() {
            return Err(bad_field("from", "Say whose name you want to change."));
        }
        if to.is_empty() || to.chars().count() > NAME_MAX || to.chars().any(char::is_control) {
            return Err(bad_field(
                "to",
                format!("Give a name of 1 to {NAME_MAX} characters."),
            ));
        }
        if from == to {
            return self.speakers_json(&m.id, 0).await;
        }
        let renamed = store::rename_speaker(&self.records, &self.org, &m.id, from, to).await?;
        if renamed == 0 {
            return Err(bad_field("from", "Nobody in this meeting has that name."));
        }
        store::log(
            &self.records,
            &self.org,
            &m.id,
            &self.email,
            "speaker-renamed",
            &format!("{from} to {to}"),
        )
        .await;
        self.speakers_json(&m.id, renamed).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(speaker: &str, text: &str, from: Option<i64>, to: Option<i64>) -> Line {
        Line {
            seg: 0,
            n: 0,
            start_ms: from,
            end_ms: to,
            speaker: speaker.into(),
            text: text.into(),
        }
    }

    #[test]
    fn counts_lines_words_and_time_per_name_and_keeps_unnamed_lines_apart() {
        let lines = [
            line("Asha", "We ship on Friday", Some(0), Some(10_000)),
            line("Ravi", "Good", Some(10_000), None),
            line("Asha", "Great", Some(20_000), None),
            line("", "Who is that", Some(25_000), Some(26_000)),
            line("Ravi", "No times", None, None),
        ];
        let (named, unnamed) = speakers_of(&lines);
        assert_eq!(named.len(), 2);
        // Ravi's open line runs to the next one (10 s); Asha's last runs to the next (5 s).
        assert_eq!(
            (
                named[0].name.as_str(),
                named[0].lines,
                named[0].words,
                named[0].seconds,
                named[0].share
            ),
            ("Asha", 2, 5, 15, 60)
        );
        assert_eq!(
            (
                named[1].name.as_str(),
                named[1].lines,
                named[1].seconds,
                named[1].share
            ),
            ("Ravi", 2, 10, 40)
        );
        assert_eq!((unnamed.lines, unnamed.words, unnamed.seconds), (1, 3, 1));
        let (none, blank) = speakers_of(&[]);
        assert!(none.is_empty() && blank.lines == 0);
        // An open line never counts for longer than half a minute.
        let (long, _) = speakers_of(&[
            line("A", "x", Some(0), None),
            line("B", "y", Some(600_000), None),
        ]);
        assert_eq!(long[0].seconds, 30);
    }
}
