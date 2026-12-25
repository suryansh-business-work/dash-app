//! The questions of the booking form. An event may have questions of a kind (a short or long text, a choice, a tick box);
//! a service or an event may also have plain lines, each a question with a text as its answer.

use crate::bookings::Answer;
use crate::cx::{Read, Rec, Values, bad, text};
use crate::events;
use portal_engine::error::ApiResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How many questions one event may ask, and how many options one of them may have.
const MOST: usize = 30;
const OPTIONS: usize = 30;

fn short() -> String {
    "text".into()
}

/// One question of the booking form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub text: String,
    /// text (short), long, choice (one of the options) or tick (a box).
    #[serde(default = "short")]
    pub kind: String,
    /// What to choose from, for a choice.
    #[serde(default)]
    pub options: Vec<String>,
    /// An answer is needed; a box has to be ticked.
    #[serde(default)]
    pub needed: bool,
}

/// The questions as they are kept: trimmed and checked.
pub fn ready(given: &[Question]) -> ApiResult<Vec<Question>> {
    if given.len() > MOST {
        return Err(bad("asks", format!("Use at most {MOST} questions.")));
    }
    given.iter().enumerate().map(|(i, q)| one(i, q)).collect()
}

fn one(i: usize, q: &Question) -> ApiResult<Question> {
    let at = |key: &str| format!("asks.{i}.{key}");
    let words = text(&at("text"), &q.text, 300)?;
    if words.is_empty() {
        return Err(bad(&at("text"), "Write the question."));
    }
    if !["text", "long", "choice", "tick"].contains(&q.kind.as_str()) {
        return Err(bad(&at("kind"), "Choose one of the options."));
    }
    let mut options: Vec<String> = Vec::new();
    if q.kind == "choice" {
        for o in &q.options {
            let o = text(&at("options"), o, 100)?;
            if !o.is_empty() && !options.contains(&o) {
                options.push(o);
            }
        }
        if !(2..=OPTIONS).contains(&options.len()) {
            let why = format!("Give 2 to {OPTIONS} different options.");
            return Err(bad(&at("options"), why));
        }
    }
    Ok(Question {
        text: words,
        options,
        ..q.clone()
    })
}

/// The lines of the field `questions`: a `*` at the end asks for an answer.
fn lines(v: &Values) -> impl Iterator<Item = Question> + '_ {
    let all = v.s("questions").lines().map(str::trim);
    all.filter(|l| !l.is_empty()).map(|l| Question {
        text: l.trim_end_matches('*').trim_end().to_owned(),
        kind: short(),
        options: Vec::new(),
        needed: l.ends_with('*'),
    })
}

/// Everything a service or an event asks: its lines first, then its questions of a kind.
pub fn of(rec: &Rec) -> ApiResult<Vec<Question>> {
    let detail: events::Detail = rec.detail()?;
    let kinds = detail.plan.map(|p| p.asks).unwrap_or_default();
    Ok(lines(&rec.v).chain(kinds).collect())
}

/// The questions as the booking page gets them.
pub fn json(rec: &Rec) -> ApiResult<Value> {
    let one = |q: Question| json!({ "question": q.text, "needed": q.needed, "kind": q.kind, "options": q.options });
    Ok(of(rec)?.into_iter().map(one).collect())
}

/// The answers of one booking, checked. The team may leave out what is needed.
pub fn answers(of: Vec<Question>, given: &[String], team: bool) -> ApiResult<Vec<Answer>> {
    let mut out = Vec::new();
    for (i, q) in of.into_iter().enumerate() {
        let field = format!("answers.{i}");
        let said = given.get(i).map_or("", String::as_str);
        let answer = match q.kind.as_str() {
            "tick" => ticked(said),
            "long" => text(&field, said, 4000)?,
            _ => text(&field, said, 1000)?,
        };
        if q.kind == "choice" && !answer.is_empty() && !q.options.contains(&answer) {
            return Err(bad(&field, "Choose one of the options."));
        }
        let tick = q.kind == "tick";
        if q.needed && !team && (answer.is_empty() || (tick && answer == NO)) {
            let why = if tick {
                "Please tick this."
            } else {
                "Please answer this."
            };
            return Err(bad(&field, why));
        }
        out.push(Answer {
            question: q.text,
            answer,
        });
    }
    Ok(out)
}

pub const YES: &str = "Yes";
const NO: &str = "No";

fn ticked(said: &str) -> String {
    let yes = ["yes", "true", "on", "1"].contains(&said.trim().to_lowercase().as_str());
    if yes { YES } else { NO }.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cx::values;

    fn question(kind: &str, options: &[&str], needed: bool) -> Question {
        Question {
            text: " Which size? ".into(),
            kind: kind.into(),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            needed,
        }
    }

    #[test]
    fn reads_plain_lines_as_before() {
        let v = values(json!({ "questions": "Any injuries?*\n\n How did you find us? " }));
        let all: Vec<(String, bool)> = lines(&v).map(|q| (q.text, q.needed)).collect();
        assert_eq!(
            all,
            [
                ("Any injuries?".into(), true),
                ("How did you find us?".into(), false)
            ]
        );
    }

    #[test]
    fn questions_are_checked_before_they_are_kept() {
        let kept = ready(&[question("choice", &["S", " M ", "S", ""], true)]).unwrap();
        assert_eq!(kept[0].options, ["S", "M"]);
        assert_eq!(kept[0].text, "Which size?");
        assert!(
            ready(&[question("text", &["S"], true)]).unwrap()[0]
                .options
                .is_empty()
        );
        for wrong in [
            question("choice", &["S"], false),
            question("colour", &[], false),
            Question::default(),
        ] {
            assert!(ready(&[wrong]).is_err());
        }
        assert!(ready(&vec![question("text", &[], false); 31]).is_err());
    }

    #[test]
    fn answers_fit_their_kind() {
        let say = |q: Question, said: &str, team: bool| {
            answers(vec![q], &[said.to_owned()], team).map(|a| a[0].answer.clone())
        };
        let size = || question("choice", &["S", "M"], true);
        assert_eq!(say(size(), "M", false).unwrap(), "M");
        assert!(say(size(), "XL", true).is_err());
        assert!(say(size(), "", false).is_err());
        assert_eq!(say(size(), "", true).unwrap(), "");
        let tick = || question("tick", &[], true);
        assert_eq!(say(tick(), "true", false).unwrap(), YES);
        assert!(say(tick(), "", false).is_err());
        let said = say(question("text", &[], true), "No", false);
        assert_eq!(said.unwrap(), NO, "a word like any other");
        assert_eq!(say(tick(), "", true).unwrap(), NO);
        assert!(say(question("long", &[], false), &"a".repeat(3000), false).is_ok());
        assert!(say(question("text", &[], false), &"a".repeat(3000), false).is_err());
    }
}
