//! The words of a page: reads its HTML from end to end, hands over every text a visitor reads and every address of the
//! site itself, and puts back what it is given. What it does not touch stays letter by letter as it was.

use portal_engine::mail::escape;
use std::borrow::Cow;

/// Elements whose inside is not read out to anyone.
const RAW: [&str; 4] = ["script", "style", "textarea", "noscript"];
/// Attributes that are read by a visitor.
const SPOKEN: [&str; 4] = ["alt", "title", "placeholder", "aria-label"];

/// What is found on the way.
pub enum Piece<'a> {
    Text(&'a str),
    /// The address a link leads to.
    Link(&'a str),
}

/// Text of HTML as it reads: `&amp;` and the like as their letters.
fn plain(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let letter = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            code => {
                let code = code.strip_prefix('#')?;
                let n = match code.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => code.parse(),
                };
                char::from_u32(n.ok()?)
            }
        });
        if let (Some(c), Some(e)) = (letter, end) {
            out.push(c);
            rest = &rest[e + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// One line, without the space around it: how a text is kept and found again.
pub fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Is there a word in it? Numbers, prices and arrows are the same in every language.
pub fn has_words(s: &str) -> bool {
    s.chars().any(char::is_alphabetic)
}

/// The end of the tag that starts at the beginning of `s`: its `>` outside quotation marks.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, b) in s.bytes().enumerate() {
        match (quote, b) {
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return Some(i),
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
    }
    None
}

fn name_of(tag: &str) -> String {
    tag.trim_start_matches(['<', '/'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The attributes of a tag: name, and where its value stands in the tag.
fn attributes(tag: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let b = tag.as_bytes();
    let mut out = Vec::new();
    let mut i = tag.find(|c: char| c.is_whitespace()).unwrap_or(b.len());
    while i < b.len() {
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = tag[start..i].to_ascii_lowercase();
        let mut at = i;
        while at < b.len() && b[at].is_ascii_whitespace() {
            at += 1;
        }
        if b.get(at) != Some(&b'=') {
            continue;
        }
        at += 1;
        while at < b.len() && b[at].is_ascii_whitespace() {
            at += 1;
        }
        let (from, to) = match b.get(at) {
            Some(q @ (b'"' | b'\'')) => {
                let from = at + 1;
                let to = b[from..].iter().position(|c| c == q);
                (from, to.map_or(b.len(), |n| from + n))
            }
            _ => {
                let to = b[at.min(b.len())..]
                    .iter()
                    .position(|c| c.is_ascii_whitespace() || *c == b'>');
                (at, to.map_or(b.len(), |n| at + n))
            }
        };
        out.push((name, from..to));
        i = to + 1;
    }
    out
}

fn text<'a>(s: &'a str, change: &mut impl FnMut(Piece<'_>) -> Option<String>) -> Cow<'a, str> {
    let read = plain(s);
    let words = tidy(&read);
    if !has_words(&words) {
        return Cow::Borrowed(s);
    }
    let Some(new) = change(Piece::Text(&words)) else {
        return Cow::Borrowed(s);
    };
    let inner = s.trim();
    let from = s.len() - s.trim_start().len();
    let (before, after) = (&s[..from], &s[from + inner.len()..]);
    Cow::Owned(format!("{before}{}{after}", escape(&new)))
}

/// `html` with every text and link that `change` answers put in place of the one before. What stands in an element
/// marked `translate="no"` is left as it is.
pub fn each(html: &str, mut change: impl FnMut(Piece<'_>) -> Option<String>) -> String {
    let mut out = String::with_capacity(html.len() + html.len() / 8);
    let mut rest = html;
    // The element nothing is changed in, and how many of its kind are open.
    let mut kept: Option<(String, usize)> = None;
    while let Some(at) = rest.find('<') {
        let (words, tail) = rest.split_at(at);
        if kept.is_some() {
            out.push_str(words);
        } else {
            out.push_str(&text(words, &mut change));
        }
        rest = tail;
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |e| e + 3);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let is_tag =
            rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let Some(end) = tag_end(rest).filter(|_| is_tag) else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        let (tag, tail) = rest.split_at(end + 1);
        rest = tail;
        let name = name_of(tag);
        let closes = tag.starts_with("</");
        if let Some((outer, open)) = &mut kept {
            out.push_str(tag);
            if *outer == name {
                *open = if closes { *open - 1 } else { *open + 1 };
            }
            if *open == 0 {
                kept = None;
            }
            continue;
        }
        if closes {
            out.push_str(tag);
            continue;
        }
        let mut done = 0;
        for (key, value) in attributes(tag) {
            let said = &tag[value.clone()];
            let new = if SPOKEN.contains(&key.as_str()) {
                let words = tidy(&plain(said));
                has_words(&words)
                    .then(|| change(Piece::Text(&words)))
                    .flatten()
            } else if key == "href" && name == "a" {
                change(Piece::Link(&plain(said)))
            } else if key == "translate" && said.eq_ignore_ascii_case("no") {
                kept = Some((name.clone(), 1));
                None
            } else {
                None
            };
            if let Some(new) = new {
                out.push_str(&tag[done..value.start]);
                out.push_str(&escape(&new));
                done = value.end;
            }
        }
        out.push_str(&tag[done..]);
        if RAW.contains(&name.as_str()) {
            let close = format!("</{name}");
            let end = rest.to_ascii_lowercase().find(&close).unwrap_or(rest.len());
            out.push_str(&rest[..end]);
            rest = &rest[end..];
        }
    }
    if kept.is_some() {
        out.push_str(rest);
    } else {
        out.push_str(&text(rest, &mut change));
    }
    out
}

/// The link `to` as it stands in the pages of `market`; none when it leaves the site or leads to a file.
pub fn link(to: &str, market: &str, others: &[String]) -> Option<String> {
    let path = to.split(['?', '#']).next().unwrap_or_default();
    let first = path
        .strip_prefix('/')?
        .split('/')
        .next()
        .unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default();
    let own = first.is_empty() && path != "/" || ["api", "media"].contains(&first);
    if own || last.contains('.') || others.iter().any(|m| m == first) {
        return None;
    }
    Some(if path == "/" {
        format!("/{market}{}", &to[1..])
    } else {
        format!("/{market}{to}")
    })
}

#[cfg(test)]
mod unit {
    use super::*;

    fn loud(html: &str) -> String {
        each(html, |p| match p {
            Piece::Text(t) => Some(t.to_uppercase()),
            Piece::Link(to) => link(to, "de-at", &["hi".into()]),
        })
    }

    #[test]
    fn only_what_is_read_changes() {
        for (before, after) in [
            (
                "<h1 class=\"a>b\"> Hi\n there </h1>",
                "<h1 class=\"a>b\"> HI THERE </h1>",
            ),
            (
                "Tom &amp; Jo&#39;s &#x41;&unknown; & co",
                "TOM &amp; JO&#39;S A&amp;UNKNOWN; &amp; CO",
            ),
            ("<b>12,50 €</b> → <i>a</i>", "<b>12,50 €</b> → <i>A</i>"),
            (
                "<img alt='a dog' src=x.png title=pet>",
                "<img alt='A DOG' src=x.png title=PET>",
            ),
            (
                "<!-- note --><script>if(a<b)x</script><STYLE>p{}</STYLE>x",
                "<!-- note --><script>if(a<b)x</script><STYLE>p{}</STYLE>X",
            ),
            (
                "<p translate=\"no\">Acme <p>b</p> c</p> d",
                "<p translate=\"no\">Acme <p>b</p> c</p> D",
            ),
            ("1 < 2 and <b", "1 < 2 AND <B"),
            (
                "<input disabled placeholder=\"Your name\" / >",
                "<input disabled placeholder=\"YOUR NAME\" / >",
            ),
            (
                "<a href=\"/a?x=1&amp;y=2\">go</a>",
                "<a href=\"/de-at/a?x=1&amp;y=2\">GO</a>",
            ),
        ] {
            assert_eq!(loud(before), after, "{before}");
        }
    }

    #[test]
    fn links_stay_in_the_language_of_the_page() {
        let to = |s: &str| link(s, "de", &["de".into(), "hi".into()]);
        assert_eq!(to("/").as_deref(), Some("/de"));
        assert_eq!(to("/#top").as_deref(), Some("/de#top"));
        assert_eq!(to("/journal?page=2").as_deref(), Some("/de/journal?page=2"));
        for other in [
            "https://a.co/x",
            "//a.co",
            "#top",
            "mailto:a@b.co",
            "/media/acme/1",
            "/api/x",
            "/price.pdf",
            "/hi/about",
            "/de",
        ] {
            assert_eq!(to(other), None, "{other}");
        }
    }
}
