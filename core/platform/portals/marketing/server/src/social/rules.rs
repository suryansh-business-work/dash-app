//! Fixed answers: a word in a comment or a direct message, or somebody's first message, brings a text the
//! organization wrote. A rule may hand over a file or a page ("comment GUIDE and get the PDF"): under chosen posts
//! only, for every comment if wanted, and with a few words under the post once the message is out. The rule that fits
//! most narrowly answers, the oldest among equals; [`super::automation::check`] holds the limits.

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
    /// Up to 20 words or short phrases; none for welcome, or when every comment counts.
    pub words: Vec<String>,
    /// Every comment counts, whatever it says (only for comments).
    pub any: bool,
    /// Only comments under these posts: what the network calls them, or the ids of `posts` records; none for all.
    pub posts: Vec<String>,
    /// An https address the message hands over, such as a PDF: it takes the place of {link}, or follows the text.
    pub link: String,
    /// With a direct message: also said under the post, once the message is out. Empty for nothing.
    pub public: String,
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
                _ if self.any => true,
                (_, true) => only(&self.words, text),
                _ => found(&self.words, text).is_some(),
            }
    }

    /// Does it work under this post? `names` is what the post is called: at the network, and here.
    pub fn under(&self, names: &[&str]) -> bool {
        self.posts.is_empty() || self.posts.iter().any(|p| names.contains(&p.as_str()))
    }

    /// The text with the link in it.
    fn with_link(&self) -> String {
        match self.link.as_str() {
            "" => self.text.clone(),
            link if self.text.contains("{link}") => self.text.replace("{link}", link),
            link => format!("{}\n{link}", self.text),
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
            self.trigger != "welcome" && !self.any && !some,
            "words",
            "Write at least one word, with letters or digits",
        );
        check(
            self.any && self.trigger != "comment",
            "any",
            "Only comments can all be answered",
        );
        check(
            self.trigger != "comment" && !self.posts.is_empty(),
            "posts",
            "Only comments belong to a post",
        );
        check(self.posts.len() > 50, "posts", "Pick at most 50 posts");
        let link = &self.link;
        let bad = !link.is_empty()
            && (!link.starts_with("https://")
                || link.len() > 500
                || link.contains(|c: char| c.is_whitespace() || c == '{' || c == '}'));
        check(
            bad,
            "link",
            "Give an https address of at most 500 characters",
        );
        check(
            !self.public.is_empty() && (self.trigger != "comment" || self.action != "message"),
            "public",
            "Only a direct message to a commenter comes with words under the post",
        );
        check(
            self.public.chars().count() > 500,
            "public",
            "Use at most 500 characters",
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
    a.text = match fill(records, &rule.org, &rule.data.with_link(), who).await? {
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
    // Somebody who comments for something asked for it: it goes out at night too.
    a.asked = rule.data.trigger == "comment" && rule.data.action == "message";
    Ok(Ok(()))
}

/// The words under the post that follow a rule's direct message, when the rule has some and the network takes them.
pub async fn also(
    records: &Records,
    rule: &Row<Rule>,
    who: &[(&str, &str)],
    a: &mut Action,
) -> ApiResult<bool> {
    if rule.data.public.is_empty() {
        return Ok(false);
    }
    let Ok(text) = fill(records, &rule.org, &rule.data.public, who).await? else {
        return Ok(false);
    };
    if crate::api_social::check_reply(&a.network, &text).is_err() {
        return Ok(false);
    }
    a.text = text;
    a.source = "rule".into();
    a.rule.clone_from(&rule.id);
    a.rule_name.clone_from(&rule.data.name);
    a.state = "scheduled".into();
    a.also = true;
    Ok(true)
}

/// The rules that work, in the order they are asked: those of chosen posts first, those for every comment last.
pub async fn active(records: &Records, org: &str) -> ApiResult<Vec<Row<Rule>>> {
    let mut rows = store::find::<Rule>(records, org, doc! { "data.on": true }).await?;
    rows.reverse();
    rows.sort_by_key(|r| (r.data.any, r.data.posts.is_empty()));
    Ok(rows)
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut rows = store::find::<Rule>(records, org, doc! {}).await?;
    rows.reverse();
    let mut out = Vec::new();
    for r in rows {
        let sent = doc! { "data.source": "rule", "data.rule": &r.id, "data.state": "sent",
        "data.also": { "$ne": true }, "at": { "$gte": now_ms() - 7 * super::DAY } };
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
    r.link = r.link.trim().to_owned();
    r.public = r.public.trim().to_owned();
    r.posts.retain(|p| !p.trim().is_empty());
    if r.trigger == "welcome" || r.any {
        r.words.clear();
        r.exact = false;
    }
    let mut problems = r.problems();
    let words: Vec<(&str, &str)> = vec![("name", "Asha"), ("handle", "asha")];
    let filled = fill(records, org, &r.with_link(), &words).await?;
    if let Err(why) = &filled {
        problems.push(("text", why));
    }
    let under = fill(records, org, &r.public, &words).await?;
    if let Err(why) = &under {
        problems.push(("public", why));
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
    fn hands_over_a_link_under_chosen_posts() {
        let mut r = Rule {
            trigger: "comment".into(),
            any: true,
            text: "Here".into(),
            ..Rule::default()
        };
        assert!(r.fits("comment", "a", "anything at all") && !r.fits("message", "a", "x"));
        assert!(r.under(&["p1", ""]));
        r.posts = vec!["p2".into()];
        assert!(!r.under(&["p1", ""]) && r.under(&["p1", "p2"]));
        assert_eq!(r.with_link(), "Here");
        r.link = "https://x.test/a.pdf".into();
        assert_eq!(r.with_link(), "Here\nhttps://x.test/a.pdf");
        r.text = "Get {link} now".into();
        assert_eq!(r.with_link(), "Get https://x.test/a.pdf now");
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
