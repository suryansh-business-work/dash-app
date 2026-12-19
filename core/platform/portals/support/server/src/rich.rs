//! Rich text of replies. What the editor sends is never kept as it came: it is read piece by piece and written anew
//! from a short list of tags, without attributes except the address of a link, and with every bit of text escaped by the
//! engine. So nothing that runs can be in a record, whoever sent it. The pages clean it once more when they show it.
//!
//! The same reading gives the plain text of the message, which emails, transcripts, search and tools use.

use crate::rules;
use portal_engine::mail::escape;

/// The most characters of HTML a message may be sent as, tags included.
pub const LONGEST: usize = 40_000;
/// Deeper nesting than this is somebody playing.
const DEEPEST: usize = 30;

/// A message both ways: what the pages show and the same in plain text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rich {
    pub html: String,
    pub text: String,
}

/// The tag kept for what the editor (or a paste) calls it; None for one that goes while its text stays.
fn kept(name: &str) -> Option<&'static str> {
    Some(match name {
        "p" | "div" => "p",
        "br" => "br",
        "strong" | "b" => "strong",
        "em" | "i" => "em",
        "u" => "u",
        "s" | "strike" | "del" => "s",
        "ul" => "ul",
        "ol" => "ol",
        "li" => "li",
        "blockquote" => "blockquote",
        "pre" => "pre",
        "code" => "code",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "h3",
        "a" => "a",
        _ => return None,
    })
}

/// Tags whose content is not text for people.
const SILENT: [&str; 10] = [
    "script", "style", "iframe", "template", "noscript", "svg", "math", "title", "textarea",
    "object",
];

fn decoded(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let letter = end.and_then(|e| entity(&rest[1..e]));
        match (letter, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    let code = name.strip_prefix('#');
    match (name, code) {
        ("amp", _) => Some('&'),
        ("lt", _) => Some('<'),
        ("gt", _) => Some('>'),
        ("quot", _) => Some('"'),
        ("apos", _) => Some('\''),
        ("nbsp", _) => Some(' '),
        (_, Some(n)) => {
            let hex = n.strip_prefix(['x', 'X']);
            let n = hex.map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok());
            n.and_then(char::from_u32).filter(|c| !c.is_control())
        }
        _ => None,
    }
}

/// Where the tag that starts `s` ends: the `>` outside quotes.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(i),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    None
}

/// The value of `href` inside a tag.
fn href_of(tag: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("href") {
        let at = from + found;
        from = at + 4;
        let before = lower[..at].chars().next_back();
        let after = tag[from..].trim_start();
        if !before.is_some_and(|c| c.is_whitespace() || c == '/') || !after.starts_with('=') {
            continue;
        }
        let value = after[1..].trim_start();
        let raw = match value.chars().next()? {
            q @ ('"' | '\'') => value[1..].split(q).next().unwrap_or_default(),
            _ => value.split_whitespace().next().unwrap_or_default(),
        };
        return Some(decoded(raw));
    }
    None
}

/// An address people may be sent to: the web, a mail or a phone number. Anything else (`javascript:`, `data:`) is none.
fn safe_link(href: &str) -> Option<String> {
    let url = url::Url::parse(href.trim()).ok()?;
    match url.scheme() {
        "http" | "https" if url.username().is_empty() && url.password().is_none() => {}
        "mailto" | "tel" => {}
        _ => return None,
    }
    Some(url.to_string()).filter(|u| u.chars().count() <= 2000)
}

#[derive(Default)]
struct Writer {
    html: String,
    text: String,
    open: Vec<&'static str>,
    /// Line ends the plain text owes before its next word.
    breaks: usize,
    /// "- " or "2. ", before the first word of a list item.
    marker: String,
    /// The numbers of the open lists; None for one with bullets.
    lists: Vec<Option<usize>>,
    link: Option<(String, usize)>,
}

impl Writer {
    fn owe(&mut self, lines: usize) {
        // Inside a list item that has no word yet, the marker and the word stay on one line.
        if self.marker.is_empty() {
            self.breaks = self.breaks.max(lines);
        }
    }

    fn say(&mut self, words: &str) {
        let pre = self.open.contains(&"pre");
        let mut plain = if pre {
            words.to_owned()
        } else {
            let mut joined = words.split_whitespace().collect::<Vec<_>>().join(" ");
            if words.starts_with(char::is_whitespace) && !joined.is_empty() {
                joined.insert(0, ' ');
            }
            if words.ends_with(char::is_whitespace) {
                joined.push(' ');
            }
            joined
        };
        self.html
            .push_str(&escape(if pre { words } else { &plain }));
        let fresh = self.text.is_empty() || self.breaks > 0 || !self.marker.is_empty();
        if fresh && !pre {
            plain = plain.trim_start().to_owned();
        }
        if plain.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push_str(&"\n".repeat(self.breaks));
        }
        self.breaks = 0;
        self.text.push_str(&std::mem::take(&mut self.marker));
        self.text.push_str(&plain);
    }

    fn start(&mut self, tag: &'static str, raw: &str) {
        if tag == "br" {
            self.html.push_str("<br>");
            self.breaks = (self.breaks + 1).min(2);
            return;
        }
        if self.open.len() >= DEEPEST {
            return;
        }
        match tag {
            "a" => {
                let Some(href) = href_of(raw).and_then(|h| safe_link(&h)) else {
                    return;
                };
                self.end("a");
                self.html.push_str(&format!(
                    "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer nofollow\">",
                    escape(&href)
                ));
                self.link = Some((href, self.text.len()));
                self.open.push("a");
                return;
            }
            "ul" => self.lists.push(None),
            "ol" => self.lists.push(Some(0)),
            "li" => {
                self.marker.clear();
                self.owe(1);
                let deep = "  ".repeat(self.lists.len().saturating_sub(1));
                let number = self.lists.last_mut().and_then(Option::as_mut);
                self.marker = number.map_or_else(
                    || format!("{deep}- "),
                    |n| {
                        *n += 1;
                        format!("{deep}{n}. ")
                    },
                );
            }
            "p" | "h3" | "blockquote" | "pre" => {
                let lines = if self.lists.is_empty() { 2 } else { 1 };
                self.owe(lines);
            }
            _ => {}
        }
        self.html.push_str(&format!("<{tag}>"));
        self.open.push(tag);
    }

    fn end(&mut self, tag: &str) {
        let Some(at) = self.open.iter().rposition(|t| *t == tag) else {
            return;
        };
        while self.open.len() > at {
            let t = self.open.pop().unwrap_or_default();
            self.html.push_str(&format!("</{t}>"));
            match t {
                "a" => {
                    // "Our terms (https://…)": the words alone would lose the address.
                    if let Some((href, from)) = self.link.take() {
                        let said = self.text.get(from..).unwrap_or_default().trim().to_owned();
                        let bare = href.trim_end_matches('/');
                        let own = bare.split_once(':').map_or(bare, |(_, rest)| rest);
                        if !said.is_empty() && said.trim_end_matches('/') != bare && said != own {
                            self.text.push_str(&format!(" ({href})"));
                        }
                    }
                }
                "ul" | "ol" => {
                    self.lists.pop();
                    self.marker.clear();
                    self.owe(if self.lists.is_empty() { 2 } else { 1 });
                }
                "li" => self.owe(1),
                "p" | "h3" | "blockquote" | "pre" => {
                    self.owe(if self.lists.is_empty() { 2 } else { 1 });
                }
                _ => {}
            }
        }
    }
}

/// Reads `raw` and writes what may be kept of it.
pub fn clean(raw: &str) -> Rich {
    let mut w = Writer::default();
    let mut rest = raw;
    while let Some(at) = rest.find('<') {
        if at > 0 {
            w.say(&decoded(&rest[..at]));
        }
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let closing = rest[1..].starts_with('/');
        let body = &rest[1 + usize::from(closing)..];
        let name: String = body
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            // "a < b", or "<!doctype>" and "<?xml?>", which end like a tag.
            if rest[1..].starts_with(['!', '?', '/']) {
                rest = tag_end(rest).map_or("", |e| &rest[e + 1..]);
            } else {
                w.say("<");
                rest = &rest[1..];
            }
            continue;
        }
        let Some(end) = tag_end(body) else {
            rest = "";
            break;
        };
        rest = &body[end + 1..];
        if SILENT.contains(&name.as_str()) {
            if !closing {
                let lower = rest.to_ascii_lowercase();
                let close = lower.find(&format!("</{name}"));
                rest = close.map_or("", |c| {
                    let tail = &rest[c..];
                    tag_end(tail).map_or("", |e| &tail[e + 1..])
                });
            }
            continue;
        }
        match kept(&name) {
            Some("br") => w.start("br", ""),
            Some(tag) if closing => w.end(tag),
            Some(tag) => w.start(tag, &body[..end]),
            None => {}
        }
    }
    if !rest.is_empty() {
        w.say(&decoded(rest));
    }
    if let Some(first) = w.open.first().copied() {
        let outermost = w.open.iter().position(|t| *t == first).unwrap_or(0);
        while w.open.len() > outermost {
            let last = w.open[w.open.len() - 1];
            w.end(last);
        }
    }
    Rich {
        html: w.html,
        text: w.text.trim().to_owned(),
    }
}

/// A message as it was written: HTML from the editor, or plain text from a tool, an email or an app.
#[derive(Debug, Clone, Default)]
pub struct Words {
    /// The whole text, personal links included: what the customer is sent.
    pub text: String,
    /// What the pages show; empty for plain text.
    pub html: String,
}

impl Words {
    pub fn new(text: &str, html: Option<&str>) -> Result<Self, String> {
        let html = html.unwrap_or_default().trim();
        if html.is_empty() {
            return Ok(Self::from(text));
        }
        if html.chars().count() > LONGEST {
            return Err("This message is too long. Split it into two.".into());
        }
        let rich = clean(html);
        // A personal link is never kept in a record. Written in two styles it could hide in the tags, so such a message
        // is kept as plain text, where it is taken out.
        let secret = rules::without_links(&rich.text) != rich.text;
        Ok(Self {
            html: if secret || rich.text.is_empty() {
                String::new()
            } else {
                rich.html
            },
            text: rich.text,
        })
    }
}

impl From<&str> for Words {
    fn from(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            html: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_the_editor_writes() {
        let r = clean(
            "<p>Hi <strong>Asha</strong>,</p><p>Two steps:</p><ol><li><p>Open <em>Billing</em></p></li><li><p>Press Pay</p></li></ol><ul><li>One<ul><li>Deep</li></ul></li></ul><p>See <a href=\"https://acme.com/help?a=1&amp;b=2\" onclick=\"x()\">our help</a>.<br>Bye</p>",
        );
        assert_eq!(
            r.text,
            "Hi Asha,\n\nTwo steps:\n\n1. Open Billing\n2. Press Pay\n\n- One\n  - Deep\n\nSee our help (https://acme.com/help?a=1&b=2).\nBye"
        );
        assert!(
            r.html.contains("<ol><li><p>Open <em>Billing</em></p></li>"),
            "{}",
            r.html
        );
        assert!(
            r.html.contains("<a href=\"https://acme.com/help?a=1&amp;b=2\" target=\"_blank\" rel=\"noopener noreferrer nofollow\">our help</a>"),
            "{}",
            r.html
        );
        assert!(!r.html.contains("onclick"), "{}", r.html);
        // Cleaning what was cleaned changes nothing.
        assert_eq!(clean(&r.html), r);
    }

    #[test]
    fn nothing_that_runs_is_kept() {
        for (bad, text) in [
            ("<script>alert(1)</script>Hi", "Hi"),
            ("<SCRIPT src=//x>1</script >Hi", "Hi"),
            ("<img src=x onerror=alert(1)>Hi", "Hi"),
            ("<svg onload=alert(1)><a>x</a></svg>Hi", "Hi"),
            ("<iframe srcdoc=\"<script>1</script>\"></iframe>Hi", "Hi"),
            ("<a href=\"javascript:alert(1)\">Hi</a>", "Hi"),
            ("<a href=\"java&#115;cript:alert(1)\">Hi</a>", "Hi"),
            ("<a href=' data:text/html,x'>Hi</a>", "Hi"),
            ("<a href=\"https://me:secret@acme.com\">Hi</a>", "Hi"),
            ("<p onmouseover=\"x('>')\">Hi</p>", "Hi"),
            ("<p style=\"position:fixed\" class=x>Hi", "Hi"),
            ("<!-- <script> --><!doctype html><?xml x?>Hi", "Hi"),
            ("<form action=/x><button>Hi</button></form>", "Hi"),
            ("&lt;script&gt;Hi", "<script>Hi"),
            ("<p>Hi</p><script", "Hi"),
            ("Hi<style>p{}", "Hi"),
        ] {
            let r = clean(bad);
            assert_eq!(r.text, text, "{bad}");
            let low = r.html.to_lowercase();
            for part in [
                "<script",
                "<img",
                "<svg",
                "<iframe",
                "javascript:",
                "data:",
                "onmouse",
                "onerror",
                "style",
                "<form",
                "<button",
                "secret",
            ] {
                assert!(!low.contains(part), "{bad} -> {low}");
            }
        }
        assert_eq!(clean("a < b & c > d").html, "a &lt; b &amp; c &gt; d");
        assert_eq!(clean("a < b & c > d").text, "a < b & c > d");
    }

    #[test]
    fn broken_html_is_closed_and_deep_html_is_flat() {
        assert_eq!(clean("<p><strong>Hi").html, "<p><strong>Hi</strong></p>");
        assert_eq!(clean("</p></ul>Hi</b>").html, "Hi");
        assert_eq!(
            clean("<a href=https://a.co>x<a href='https://b.co'>y")
                .html
                .matches("</a>")
                .count(),
            2
        );
        let deep = clean(&"<blockquote>".repeat(500));
        assert_eq!(deep.html.matches("<blockquote>").count(), DEEPEST);
        assert_eq!(deep.text, "");
        let pre = clean("<pre>a\n  b</pre>");
        assert_eq!(
            (pre.text.as_str(), pre.html.as_str()),
            ("a\n  b", "<pre>a\n  b</pre>")
        );
        assert_eq!(
            clean("&#x48;&#105; &bogus; &#0; &").text,
            "Hi &bogus; &#0; &"
        );
        assert_eq!(clean("<a data-href=x href>Hi</a>").html, "Hi");
        assert_eq!(clean("<a href=\"tel:+911234\">+911234</a>").text, "+911234");
    }

    #[test]
    fn a_personal_link_leaves_no_trace_in_the_html() {
        let token = "A".repeat(30);
        let hidden = format!("<p>Open <a href=\"https://x.co/s/{token}\">this</a></p>");
        let split = format!(
            "<p>https://x.co/s/{}<b>{}</b></p>",
            &token[..15],
            &token[15..]
        );
        for html in [hidden, split] {
            let w = Words::new("", Some(&html)).unwrap();
            assert_eq!(w.html, "");
            assert!(w.text.contains(&token));
        }
        let w = Words::new("not used", Some("<p>Hi</p>")).unwrap();
        assert_eq!((w.text.as_str(), w.html.as_str()), ("Hi", "<p>Hi</p>"));
        assert_eq!(Words::new("Plain", Some("  ")).unwrap().text, "Plain");
        assert_eq!(Words::new("x", Some("<p> </p>")).unwrap().text, "");
        assert!(Words::new("", Some(&"a".repeat(LONGEST + 1))).is_err());
    }
}
