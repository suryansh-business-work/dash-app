//! The steps of a test case and what happened at each. Both are kept as plain text that people can read in a table, an
//! export or an AI client: a step per line, `Press Pay => The receipt opens`, and a mark per line,
//! `2 failed The receipt stays empty`.

use portal_engine::mcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_STEPS: usize = 100;
pub const MAX_STEP: usize = 500;
pub const MAX_NOTE: usize = 300;
const ARROW: &str = "=>";

pub const UNTESTED: &str = "untested";
pub const IN_PROGRESS: &str = "in-progress";
pub const PASSED: &str = "passed";
pub const FAILED: &str = "failed";
pub const BLOCKED: &str = "blocked";
pub const SKIPPED: &str = "skipped";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub action: String,
    pub expected: String,
}

impl Step {
    /// The step as one sentence, for a place without a column for what should happen.
    pub fn said(&self) -> String {
        match (self.action.as_str(), self.expected.as_str()) {
            (action, "") => action.to_owned(),
            ("", expected) => expected.to_owned(),
            (action, expected) => format!("{action}: {expected}"),
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The steps of a text, one per line. A line's own number ("2. ", "2) ") is dropped: the position says it.
pub fn parse(text: &str) -> Vec<Step> {
    text.lines()
        .filter_map(|line| {
            let line = one_line(line);
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            let line = match line[digits..].strip_prefix(['.', ')']) {
                Some(rest) if digits > 0 && rest.starts_with(' ') => rest.trim().to_owned(),
                _ => line,
            };
            let (action, expected) = line.split_once(ARROW).unwrap_or((line.as_str(), ""));
            let (action, expected) = (action.trim().to_owned(), expected.trim().to_owned());
            (!action.is_empty() || !expected.is_empty()).then_some(Step { action, expected })
        })
        .collect()
}

/// The text as it is kept: checked, one tidy line per step.
pub fn tidy(text: &str) -> Result<String, String> {
    let steps = parse(text);
    if steps.len() > MAX_STEPS {
        return Err(format!("Use at most {MAX_STEPS} steps."));
    }
    let mut lines = Vec::with_capacity(steps.len());
    for (i, s) in steps.iter().enumerate() {
        if s.action.is_empty() {
            return Err(format!("Step {} does not say what to do.", i + 1));
        }
        if s.action.chars().count() > MAX_STEP || s.expected.chars().count() > MAX_STEP {
            return Err(format!(
                "Step {} is too long: use at most {MAX_STEP} characters.",
                i + 1
            ));
        }
        lines.push(if s.expected.is_empty() {
            s.action.clone()
        } else {
            format!("{} {ARROW} {}", s.action, s.expected)
        });
    }
    Ok(lines.join("\n"))
}

/// What happened at one step; an empty status is a step not done yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Mark {
    /// passed, failed, blocked or skipped; empty for a step not done yet.
    #[serde(default)]
    pub status: String,
    /// What happened there.
    #[serde(default)]
    pub note: String,
}

pub fn parse_marks(text: &str, steps: usize) -> Vec<Mark> {
    let mut out = vec![Mark::default(); steps];
    for line in text.lines() {
        let mut parts = line.splitn(3, ' ');
        let at = parts
            .next()
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1));
        if let (Some(at), Some(status)) = (at, parts.next())
            && let Some(mark) = out.get_mut(at)
        {
            *mark = Mark {
                status: if status == "-" { "" } else { status }.to_owned(),
                note: parts.next().unwrap_or_default().to_owned(),
            };
        }
    }
    out
}

/// The marks as text, after checking them against the number of steps.
pub fn marks_text(marks: &[Mark], steps: usize) -> Result<String, String> {
    if marks.len() > steps {
        return Err(format!("This case has {steps} steps."));
    }
    let mut lines = Vec::new();
    for (i, m) in marks.iter().enumerate() {
        let status = m.status.trim();
        if !["", PASSED, FAILED, BLOCKED, SKIPPED].contains(&status) {
            return Err(format!(
                "Step {}: use passed, failed, blocked or skipped.",
                i + 1
            ));
        }
        let note = one_line(&m.note);
        if note.chars().count() > MAX_NOTE {
            return Err(format!(
                "Step {}: use at most {MAX_NOTE} characters in the note.",
                i + 1
            ));
        }
        if status.is_empty() && note.is_empty() {
            continue;
        }
        let status = if status.is_empty() { "-" } else { status };
        lines.push(format!("{} {status} {note}", i + 1).trim_end().to_owned());
    }
    Ok(lines.join("\n"))
}

/// The result the marks add up to.
pub fn result_of(marks: &[Mark]) -> &'static str {
    let has = |s: &str| marks.iter().any(|m| m.status == s);
    if has(FAILED) {
        FAILED
    } else if has(BLOCKED) {
        BLOCKED
    } else if marks.iter().all(|m| m.status.is_empty()) {
        UNTESTED
    } else if marks.iter().any(|m| m.status.is_empty()) {
        IN_PROGRESS
    } else if has(PASSED) {
        PASSED
    } else {
        SKIPPED
    }
}

/// How a run stands, from the status of each of its cases.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Tally {
    pub total: i64,
    pub passed: i64,
    pub failed: i64,
    pub blocked: i64,
    pub skipped: i64,
    pub left: i64,
}

pub fn tally<'a>(statuses: impl Iterator<Item = &'a str>) -> Tally {
    let mut t = Tally::default();
    for s in statuses {
        t.total += 1;
        match s {
            PASSED => t.passed += 1,
            FAILED => t.failed += 1,
            BLOCKED => t.blocked += 1,
            SKIPPED => t.skipped += 1,
            _ => t.left += 1,
        }
    }
    t
}

impl Tally {
    /// Passed, out of what could be checked (a skipped case says nothing); None for nothing to check.
    pub fn pass_rate(&self) -> Option<f64> {
        let of = self.total - self.skipped;
        #[allow(clippy::cast_precision_loss)]
        (of > 0).then(|| crate::coverage::round(self.passed as f64 * 100.0 / of as f64))
    }

    /// The figures as values of a manual-runs record.
    pub fn values(&self) -> [(&'static str, Value); 6] {
        [
            ("total", self.total.into()),
            ("passed", self.passed.into()),
            ("failed", self.failed.into()),
            ("blocked", self.blocked.into()),
            ("skipped", self.skipped.into()),
            ("left", self.left.into()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(status: &str, note: &str) -> Mark {
        Mark {
            status: status.into(),
            note: note.into(),
        }
    }

    #[test]
    fn a_step_per_line_with_what_should_happen() {
        let steps = parse(
            "1. Open the shop => The home page shows\n\n 2)  Press   Pay\n3 items => in the basket\n2.5 kg\n=>only this",
        );
        let pairs: Vec<(&str, &str)> = steps
            .iter()
            .map(|s| (s.action.as_str(), s.expected.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("Open the shop", "The home page shows"),
                ("Press Pay", ""),
                ("3 items", "in the basket"),
                ("2.5 kg", ""),
                ("", "only this")
            ]
        );
        assert_eq!(tidy("1. A=>B\n C ").unwrap(), "A => B\nC");
        assert_eq!(tidy("").unwrap(), "");
        assert!(tidy("=> x").unwrap_err().contains("Step 1"));
        let many = "a\n".repeat(MAX_STEPS + 1);
        assert!(tidy(&many).unwrap_err().contains("at most 100"));
        let long = "a".repeat(MAX_STEP + 1);
        assert!(tidy(&long).unwrap_err().contains("too long"));
    }

    #[test]
    fn marks_survive_their_text() {
        let marks = vec![
            mark("passed", ""),
            mark("", "look\nagain"),
            mark("failed", "stays empty"),
            mark("", ""),
        ];
        let text = marks_text(&marks, 4).unwrap();
        assert_eq!(text, "1 passed\n2 - look again\n3 failed stays empty");
        let back = parse_marks(&text, 4);
        assert_eq!(back[1], mark("", "look again"));
        assert_eq!(back[2], marks[2]);
        assert_eq!(back[3], mark("", ""));
        assert_eq!(
            parse_marks("9 passed\n0 passed\nx\n1", 1),
            vec![mark("", "")]
        );
        assert!(marks_text(&marks, 2).unwrap_err().contains("2 steps"));
        assert!(
            marks_text(&[mark("great", "")], 1)
                .unwrap_err()
                .contains("Step 1")
        );
        assert!(marks_text(&[mark("passed", &"x".repeat(301))], 1).is_err());
    }

    #[test]
    fn the_steps_make_the_result() {
        let of = |list: &[&str]| result_of(&list.iter().map(|s| mark(s, "")).collect::<Vec<_>>());
        assert_eq!(of(&[]), UNTESTED);
        assert_eq!(of(&["", ""]), UNTESTED);
        assert_eq!(of(&["passed", ""]), IN_PROGRESS);
        assert_eq!(of(&["passed", "skipped"]), PASSED);
        assert_eq!(of(&["skipped"]), SKIPPED);
        assert_eq!(of(&["passed", "blocked", ""]), BLOCKED);
        assert_eq!(of(&["blocked", "failed", ""]), FAILED);
    }

    #[test]
    fn a_tally_counts_every_status() {
        let t = tally(
            [
                "passed",
                "passed",
                "failed",
                "blocked",
                "skipped",
                "untested",
                "in-progress",
            ]
            .into_iter(),
        );
        assert_eq!(
            (t.total, t.passed, t.failed, t.blocked, t.skipped, t.left),
            (7, 2, 1, 1, 1, 2)
        );
        assert_eq!(t.pass_rate(), Some(33.33));
        assert_eq!(tally(["skipped"].into_iter()).pass_rate(), None);
        assert_eq!(t.values()[5], ("left", 2.into()));
    }
}
