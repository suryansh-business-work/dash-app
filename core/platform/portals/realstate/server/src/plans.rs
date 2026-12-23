//! The stages of a payment plan, written one per line as people say them: `On booking | 10 | booking`,
//! `Within 45 days | 15 | days 45`, `On plinth | 15 | stage plinth`, `On possession | 5 | possession`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub name: String,
    pub percent: f64,
    /// booking, days, stage or possession: the `trigger` of the due it makes.
    pub when: String,
    pub days: i64,
    pub stage: String,
}

impl Stage {
    fn line(&self) -> String {
        let when = match self.when.as_str() {
            "days" => format!("days {}", self.days),
            "stage" => format!("stage {}", self.stage),
            other => other.to_owned(),
        };
        format!("{} | {} | {when}", self.name, trim(self.percent))
    }
}

fn trim(n: f64) -> String {
    let s = format!("{n:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn code(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The stages of `text`, or what is wrong with it, line by line.
pub fn parse(text: &str) -> Result<Vec<Stage>, String> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let at = format!("Line {}", i + 1);
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        let [name, percent, when] = parts[..] else {
            return Err(format!("{at}: write name | percent | when."));
        };
        if name.is_empty() || name.chars().count() > 120 {
            return Err(format!(
                "{at}: give the stage a name of at most 120 characters."
            ));
        }
        let percent: f64 = percent
            .trim_end_matches('%')
            .trim()
            .parse()
            .ok()
            .filter(|p: &f64| *p > 0.0 && *p <= 100.0)
            .ok_or_else(|| format!("{at}: the percent is a number above 0, at most 100."))?;
        let words: Vec<&str> = when.split_whitespace().collect();
        let (when, days, stage) = match words[..] {
            ["booking"] => ("booking", 0, String::new()),
            ["possession"] => ("possession", 0, String::new()),
            ["days", n] => match n.parse::<i64>() {
                Ok(d) if (0..=3650).contains(&d) => ("days", d, String::new()),
                _ => return Err(format!("{at}: days is followed by 0 to 3650.")),
            },
            ["stage", c] if code(c) => ("stage", 0, c.to_owned()),
            ["stage", _] => {
                return Err(format!(
                    "{at}: a stage code has small letters, digits and dashes, such as slab-5."
                ));
            }
            _ => {
                return Err(format!(
                    "{at}: when is booking, days 30, stage plinth or possession."
                ));
            }
        };
        out.push(Stage {
            name: name.to_owned(),
            percent,
            when: when.to_owned(),
            days,
            stage,
        });
    }
    if out.is_empty() {
        return Err("Write at least one stage.".into());
    }
    if out.len() > 60 {
        return Err("Use at most 60 stages.".into());
    }
    let total: f64 = out.iter().map(|s| s.percent).sum();
    if (total - 100.0).abs() > 0.001 {
        return Err(format!("The percents add up to {}, not 100.", trim(total)));
    }
    Ok(out)
}

/// The stages written the same way every time.
pub fn tidy(stages: &[Stage]) -> String {
    stages
        .iter()
        .map(Stage::line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Splits `total` paise over the stages so that the parts add up to it exactly: the last one takes what rounding left.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn split(total: i64, stages: &[Stage]) -> Vec<i64> {
    let mut left = total;
    let mut out = Vec::with_capacity(stages.len());
    for (i, s) in stages.iter().enumerate() {
        let part = if i + 1 == stages.len() {
            left
        } else {
            (total as f64 * s.percent / 100.0).round() as i64
        };
        left -= part;
        out.push(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_ways_people_write_stages() {
        let text = "On booking | 10% | booking\n\n Within 45 days|15|days 45\nOn plinth | 25 | stage plinth\nSlab 5 | 45 | stage slab-5\nKeys | 5 | possession";
        let s = parse(text).unwrap();
        assert_eq!(s.len(), 5);
        assert_eq!((s[1].when.as_str(), s[1].days), ("days", 45));
        assert_eq!(s[3].stage, "slab-5");
        assert_eq!(tidy(&s).lines().next(), Some("On booking | 10 | booking"));
        assert_eq!(parse(&tidy(&s)).unwrap(), s);
    }

    #[test]
    fn says_what_is_wrong() {
        for (text, says) in [
            ("", "at least one"),
            ("A | 10", "Line 1: write"),
            (" | 100 | booking", "name"),
            ("A | x | booking", "percent"),
            ("A | 0 | booking", "percent"),
            ("A | 100 | days x", "days is followed"),
            ("A | 100 | stage Slab", "stage code"),
            ("A | 100 | someday", "when is"),
            ("A | 60 | booking\nB | 30 | possession", "add up to 90"),
        ] {
            let e = parse(text).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        }
        let many = (0..61)
            .map(|_| "A | 1 | booking")
            .collect::<Vec<_>>()
            .join("\n");
        assert!(parse(&many).unwrap_err().contains("60"));
    }

    #[test]
    fn splits_money_exactly() {
        let s = parse("A | 33.33 | booking\nB | 33.33 | days 30\nC | 33.34 | possession").unwrap();
        let parts = split(100_001, &s);
        assert_eq!(parts.iter().sum::<i64>(), 100_001);
        assert_eq!(parts[0], 33_330);
    }
}
