//! Fixed answers: a word in a comment or a direct message, or somebody's first message, brings a text the
//! organization wrote. The oldest rule that fits answers; [`super::automation::check`] holds the limits.

use super::queue::Action;
use super::replies::fill;
use crate::common::{conflict, fields};
use crate::store::{self, Kept, Row};
use crate::util::now_ms;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const RULES: &str = "_social_rules";
const MOST: usize = 50;

/// When somebody writes one of these words, they get this answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub on: bool,
    /// comment, message (a direct message) or welcome (somebody's first direct message).
    pub trigger: String,
    /// Up to 20 words or short phrases; none for welcome.
    pub words: Vec<String>,
    /// The whole text has to be the word, instead of only containing it.
    pub exact: bool,
    /// reply (under the post; only for comments) or message (a direct message).
    pub action: String,
    /// {name}, {first_name}, {handle} and {business} are filled in.
    pub text: String,
    /// Connections of the accounts it works for; none for all that are switched on.
    pub accounts: Vec<String>,
    /// Its answers wait for a person's yes.
    pub approve: bool,
}

impl Kept for Rule {
    const COLL: &'static str = RULES;
    const GONE: &'static str = "This rule no longer exists.";
}

/// Upper-case words without punctuation.
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_uppercase)
        .collect()
}

fn has(all: &[String], phrase: &str) -> bool {
    let p = words(phrase);
    !p.is_empty() && all.windows(p.len()).any(|w| w == p)
}

/// The first of `list` that is in `text` as whole words.
pub fn found<'a>(list: &'a [String], text: &str) -> Option<&'a String> {
    let all = words(text);
    list.iter().find(|w| has(&all, w))
}

/// Is `text` nothing but one of `list`?
pub fn only(list: &[String], text: &str) -> bool {
    let all = words(text);
    !all.is_empty() && list.iter().any(|w| words(w) == all)
}

impl Rule {
    pub fn fits(&self, trigger: &str, connection: &str, text: &str) -> bool {
        self.trigger == trigger
            && (self.accounts.is_empty() || self.accounts.iter().any(|a| a == connection))
            && match (trigger, self.exact) {
                ("welcome", _) => true,
                (_, true) => only(&self.words, text),
                _ => found(&self.words, text).is_some(),
            }
    }

    fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        let mut check = |bad: bool, field, why| {
            if bad {
                out.push((field, why));
            }
        };
        let len = self.name.chars().count();
        check(
            !(1..=80).contains(&len),
            "name",
            "Give it a name of 1 to 80 characters",
        );
        let triggers = ["comment", "message", "welcome"];
        check(
            !triggers.contains(&self.trigger.as_str()),
            "trigger",
            "Pick when it answers",
        );
        check(
            !["reply", "message"].contains(&self.action.as_str()),
            "action",
            "Pick how it answers",
        );
        check(
            self.trigger != "comment" && self.action == "reply",
            "action",
            "A direct message is answered with a direct message",
        );
        let some = !self.words.is_empty() && self.words.iter().all(|w| !words(w).is_empty());
        check(
            self.trigger != "welcome" && !some,
            "words",
            "Write at least one word, with letters or digits",
        );
        let long = self.words.len() > 20 || self.words.iter().any(|w| w.chars().count() > 40);
        check(long, "words", "Use at most 20 words of 40 characters");
        let len = self.text.chars().count();
        check(
            !(1..=1000).contains(&len),
            "text",
            "Write an answer of 1 to 1,000 characters",
        );
        out
    }
}

/// Makes a rule's answer of an action; or says why this network does not take it.
pub async fn answer(
    records: &Records,
    rule: &Row<Rule>,
    who: &[(&str, &str)],
    a: &mut Action,
) -> ApiResult<Result<(), String>> {
    a.text = match fill(records, &rule.org, &rule.data.text, who).await? {
        Ok(t) => t,
        Err(why) => return Ok(Err(why)),
    };
    let fits = if a.kind == "reply" {
        crate::api_social::check_reply(&a.network, &a.text)
    } else {
        super::chats::check_text(&a.network, &a.text, "")
    };
    if fits.is_err() {
        return Ok(fits);
    }
    a.source = "rule".into();
    a.rule.clone_from(&rule.id);
    a.rule_name.clone_from(&rule.data.name);
    a.state = if rule.data.approve {
        "waiting"
    } else {
        "scheduled"
    }
    .into();
    Ok(Ok(()))
}

pub async fn active(records: &Records, org: &str) -> ApiResult<Vec<Row<Rule>>> {
    let mut rows = store::find::<Rule>(records, org, doc! { "data.on": true }).await?;
    rows.reverse();
    Ok(rows)
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut rows = store::find::<Rule>(records, org, doc! {}).await?;
    rows.reverse();
    let mut out = Vec::new();
    for r in rows {
        let sent = doc! { "data.source": "rule", "data.rule": &r.id, "data.state": "sent",
        "at": { "$gte": now_ms() - 7 * super::DAY } };
        let mut v = r.json();
        v["sentThisWeek"] = json!(store::count::<Action>(records, org, sent).await?);
        out.push(v);
    }
    Ok(json!({ "rules": out }))
}

/// Adds a rule, or changes the one with `id`.
pub async fn store(
    records: &Records,
    org: &str,
    id: Option<&str>,
    rev: Option<i64>,
    mut r: Rule,
    by: &str,
) -> ApiResult<Value> {
    r.name = r.name.trim().to_owned();
    r.text = r.text.trim().to_owned();
    r.words = r.words.iter().map(|w| w.trim().to_owned()).collect();
    if r.trigger == "welcome" {
        r.words.clear();
        r.exact = false;
    }
    let mut problems = r.problems();
    let words: Vec<(&str, &str)> = vec![("name", "Asha"), ("handle", "asha")];
    let filled = fill(records, org, &r.text, &words).await?;
    if let Err(why) = &filled {
        problems.push(("text", why));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let all = store::find::<Rule>(records, org, doc! {}).await?;
    let same = |o: &&Row<Rule>| {
        Some(o.id.as_str()) != id && o.data.name.to_lowercase() == r.name.to_lowercase()
    };
    if all.iter().any(|o| same(&o)) {
        return Err(fields(&[("name", "Another rule has this name")]));
    }
    let Some(id) = id else {
        if all.len() >= MOST {
            return Err(conflict("There are 50 rules already. Remove one first."));
        }
        return Ok(store::add(records, org, r, by).await?.json());
    };
    let mut row = store::get::<Rule>(records, org, id).await?;
    store::fresh(&row, rev)?;
    row.data = r;
    Ok(store::put(records, &row).await?.json())
}

pub async fn remove(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    store::get::<Rule>(records, org, id).await?;
    store::remove(records, org, RULES, doc! { "_id": id }).await?;
    Ok(json!({ "removed": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_whole_words_only() {
        let list = |w: &[&str]| w.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let price = list(&["price", "how much"]);
        assert_eq!(found(&price, "What's the PRICE?").unwrap(), "price");
        assert_eq!(found(&price, "so, how much is it").unwrap(), "how much");
        assert!(found(&price, "priceless, much love").is_none());
        assert!(only(&price, " Price! ") && !only(&price, "price please") && !only(&price, "?"));
        let r = Rule {
            trigger: "comment".into(),
            words: price,
            accounts: list(&["a"]),
            ..Rule::default()
        };
        assert!(r.fits("comment", "a", "price?"));
        assert!(!r.fits("comment", "b", "price?") && !r.fits("message", "a", "price?"));
    }

    #[test]
    fn checks_a_rule() {
        let empty: Vec<&str> = Rule::default().problems().iter().map(|p| p.0).collect();
        assert_eq!(empty, ["name", "trigger", "action", "words", "text"]);
        let long = Rule {
            name: "n".into(),
            trigger: "message".into(),
            action: "reply".into(),
            words: vec!["w".repeat(41)],
            text: "t".repeat(1001),
            ..Rule::default()
        };
        let names: Vec<&str> = long.problems().iter().map(|p| p.0).collect();
        assert_eq!(names, ["action", "words", "text"]);
    }
}
