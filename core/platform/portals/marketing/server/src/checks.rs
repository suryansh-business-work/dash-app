//! The look over an email campaign before it goes out: errors stop the launch, warnings only say what may cost readers.

use crate::campaigns::{links_of, source_html};
use crate::util::text;
use serde::Serialize;
use serde_json::{Map, Value};

/// Phones show about this much of a subject.
const SUBJECT: usize = 60;
/// Gmail cuts an email after about 102 KB; the wrapping needs some of it.
const LONG: usize = 95_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    /// error or warning.
    pub level: &'static str,
    /// The part of the form it is about.
    pub field: &'static str,
    pub text: String,
}

/// The tags of one kind, each as the text between `<` and `>`.
fn tags<'a>(html: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    html.split('<').skip(1).filter_map(move |t| {
        let head = t.get(..name.len())?;
        let after = t[name.len()..].chars().next()?;
        let is = head.eq_ignore_ascii_case(name) && (after.is_whitespace() || after == '>');
        is.then(|| t.split('>').next().unwrap_or(t))
    })
}

/// The value of an attribute, or nothing when the tag has none.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!(" {name}="))? + name.len() + 2;
    let rest = &tag[at..];
    let value = match rest.chars().next() {
        Some(q @ ('"' | '\'')) => rest[1..].split(q).next(),
        _ => rest.split_whitespace().next(),
    };
    Some(value.unwrap_or_default().trim().replace("&amp;", "&"))
}

/// Does a link lead somewhere? One with a personal field in it is different for everyone and passes.
fn leads(url: &str) -> bool {
    if url.contains("{{") {
        return true;
    }
    if url.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    if let Some(to) = lower.strip_prefix("mailto:") {
        return portal_engine::values::is_email(to.split('?').next().unwrap_or(to));
    }
    if let Some(n) = lower.strip_prefix("tel:") {
        return n.chars().filter(char::is_ascii_digit).count() >= 3;
    }
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.and_then(|r| r.split(['/', '?', '#']).next())
        .is_some_and(|host| host.contains('.') && !host.starts_with('.') && !host.ends_with('.'))
}

fn plural(n: usize, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

/// What is wrong or weak in the message of an email campaign. What is missing altogether is said by its problems.
pub fn of(values: &Map<String, Value>) -> Vec<Check> {
    let get = |k: &str| text(values, k).unwrap_or_default();
    if get("channel") != "email" {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut say = |level, field, text: String| out.push(Check { level, field, text });
    let subject = get("subject");
    let length = subject.chars().count();
    if length > SUBJECT {
        let long = format!(
            "The subject has {length} characters. Phones show about {SUBJECT}: put what matters first."
        );
        say("warning", "subject", long);
    }
    let letters: Vec<char> = subject.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 5 && letters.iter().all(|c| c.is_uppercase()) {
        let loud = "The subject is all in capital letters, which spam filters dislike.";
        say("warning", "subject", loud.into());
    }
    if get("preheader").is_empty() {
        let none = "There is no preview text, so inboxes show the first words of the message.";
        say("warning", "preheader", none.into());
    }
    let body = get("body");
    if body.is_empty() {
        return out;
    }
    let html = source_html(&get("bodyMode"), &body);
    let broken: Vec<String> = tags(&html, "a")
        .filter_map(|t| attribute(t, "href"))
        .filter(|u| !leads(u))
        .collect();
    if let Some(first) = broken.first() {
        let shown = if first.is_empty() { "nothing" } else { first };
        let shown: String = shown.chars().take(80).collect();
        let n = plural(broken.len(), "link leads", "links lead");
        say("error", "body", format!("{n} nowhere: {shown}"));
    }
    let open = links_of(&html)
        .iter()
        .filter(|u| u.starts_with("http://"))
        .count();
    if open > 0 {
        let n = plural(open, "link starts", "links start");
        let why = format!("{n} with http://. Use https://, or browsers warn people.");
        say("warning", "body", why);
    }
    let pictures: Vec<&str> = tags(&html, "img").collect();
    let without = |name: &str| {
        let none = |t: &&&str| attribute(t, name).is_none_or(|v| v.is_empty());
        pictures.iter().filter(none).count()
    };
    let (lost, silent) = (without("src"), without("alt"));
    if lost > 0 {
        let n = plural(lost, "picture has", "pictures have");
        say("error", "body", format!("{n} no address"));
    }
    if silent > 0 {
        let n = plural(silent, "picture has", "pictures have");
        let why = format!("{n} no words. Say what it shows, for people who do not see pictures.");
        say("warning", "body", why);
    }
    let words = html.split('<').skip(1).filter_map(|t| t.split_once('>'));
    let words: usize = words.map(|(_, w)| w.trim().chars().count()).sum();
    if !pictures.is_empty() && words < 20 {
        let bare = "The message is almost only pictures, which spam filters dislike.";
        say("warning", "body", bare.into());
    }
    if html.len() > LONG {
        let long = "The message is so long that Gmail cuts it off, with the unsubscribe link.";
        say("warning", "body", long.into());
    }
    out
}

/// The first error by field, which stops a launch.
pub fn stops(values: &Map<String, Value>) -> Option<(&'static str, String)> {
    let error = of(values).into_iter().find(|c| c.level == "error")?;
    Some((error.field, error.text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn said(v: Value) -> Vec<(&'static str, String)> {
        let all = of(v.as_object().unwrap()).into_iter();
        all.map(|c| (c.level, c.text)).collect()
    }

    #[test]
    fn a_good_email_passes_and_whatsapp_is_not_looked_at() {
        let good = json!({ "channel": "email", "subject": "Hi {{first_name|there}}", "preheader": "News", "bodyMode": "html",
            "body": "<p>Read all about our new menu</p><a href=\"https://a.example/x?a=1&amp;b=2\">Menu</a> <a href='mailto:a@b.co?subject=x'>Mail</a>\
                <a href=\"tel:+91 98\">no</a><a href=tel:+9198>Call</a><a href=\"{{link}}\">Yours</a><img src=\"https://a.example/a.png\" alt=\"Cake\">" });
        assert_eq!(
            said(good),
            [("error", "1 link leads nowhere: tel:+91 98".into())]
        );
        assert!(said(json!({ "channel": "whatsapp" })).is_empty());
        assert_eq!(said(json!({ "channel": "email" })).len(), 1);
    }

    #[test]
    fn weak_and_broken_parts_are_named() {
        let v = json!({ "channel": "email", "subject": "BUY THIS NOW ".repeat(6), "bodyMode": "html",
            "body": "<a href=\"\">x</a><A HREF=\"#top\">y</A><a href=\"http://a.example\">z</a><a href=\"https://nowhere\">q</a><a name=\"x\">w</a>\
                <img src=\"https://a.example/a.png\"><img alt=\"\"><abbr>k</abbr>" });
        let all = said(v.clone());
        let has =
            |level: &str, part: &str| all.iter().any(|(l, t)| *l == level && t.contains(part));
        for (level, part) in [
            ("warning", "Phones show"),
            ("warning", "capital"),
            ("warning", "preview text"),
            ("error", "3 links lead nowhere: nothing"),
            ("warning", "1 link starts with http://"),
            ("error", "1 picture has no address"),
            ("warning", "2 pictures have no words"),
            ("warning", "only pictures"),
        ] {
            assert!(has(level, part), "{part}: {all:?}");
        }
        let stop = stops(v.as_object().unwrap()).unwrap();
        assert_eq!(stop.0, "body");
        let long = json!({ "channel": "email", "preheader": "x", "body": "word ".repeat(20_000) });
        assert!(said(long)[0].1.contains("Gmail"));
    }
}
