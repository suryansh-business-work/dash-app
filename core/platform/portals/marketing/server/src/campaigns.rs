//! The rules of email and WhatsApp campaigns, without a database: personal fields with a fallback, how an email is
//! built (links, hidden preview text, unsubscribe line, open pixel), who a campaign reaches and why someone is left
//! out, the sending limits, and how a message's status may move.

use crate::api_public::escape;
use crate::do_not_contact::{self, Stops};
use crate::links::{Utm, tagged};
use crate::own_fields::{self, OwnFields};
use crate::util::{email_key, flag, list, text};
use hmac::{Hmac, KeyInit, Mac};
use portal_engine::records::RecordView;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::Sha256;
use std::collections::{HashMap, HashSet};

/// The channels this portal sends itself; campaigns on other channels are kept by hand.
pub const SENDS: [&str; 2] = ["email", "whatsapp"];
/// The longest message a task can carry (the engine's long text), tracked links and unsubscribe line included.
pub const MAX_MESSAGE: usize = 10_000;
/// The most addresses a test goes to.
pub const MAX_TEST: usize = 10;

/// The personal fields a message may use, with the name people see.
pub const VARIABLES: [(&str, &str); 9] = [
    ("name", "Full name"),
    ("first_name", "First name"),
    ("last_name", "Last name"),
    ("company", "Company"),
    ("city", "City"),
    ("email", "Email"),
    ("phone", "Phone"),
    ("handle", "Social handle"),
    ("organization", "Your organization"),
];

pub type Person = HashMap<String, String>;

/// A contact's values for the personal fields; an own field nothing is known for is empty.
pub fn person(values: &Map<String, Value>, organization: &str, own: &OwnFields) -> Person {
    let get = |k: &str| text(values, k).unwrap_or_default();
    let name = get("name");
    // A contact without a name is stored under its address: "hello@shop.com" is nobody's first name.
    let real = if name.contains('@') {
        ""
    } else {
        name.as_str()
    };
    let mut words = real.split_whitespace();
    let first = words.next().unwrap_or_default().to_owned();
    let last = words.next_back().unwrap_or_default().to_owned();
    let mut out = HashMap::from([
        ("name", real.to_owned()),
        ("first_name", first),
        ("last_name", last),
        ("company", get("company")),
        ("city", get("city")),
        ("email", get("email")),
        ("phone", get("phone")),
        ("handle", get("handle")),
        ("organization", organization.to_owned()),
    ])
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect::<Person>();
    out.extend(own.items.iter().map(|f| (f.key.clone(), String::new())));
    let known = own_fields::values(values);
    out.extend(known.into_iter().filter(|(k, _)| own.has(k)));
    out
}

enum Part<'a> {
    Text(&'a str),
    Field {
        raw: &'a str,
        key: String,
        fallback: &'a str,
    },
}

/// The text between fields, and each `{{field|fallback}}`.
fn parts(source: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else {
            break;
        };
        if start > 0 {
            out.push(Part::Text(&rest[..start]));
        }
        let raw = &rest[start..start + len + 2];
        let inner = &raw[2..raw.len() - 2];
        let (key, fallback) = inner.split_once('|').unwrap_or((inner, ""));
        out.push(Part::Field {
            raw,
            key: key.trim().to_lowercase(),
            fallback: fallback.trim(),
        });
        rest = &rest[start + len + 2..];
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest));
    }
    out
}

/// Fills the personal fields: the person's value, else the fallback, else nothing. In HTML a value is escaped (the
/// fallback is part of the message and already HTML). Unknown fields stay as they are written.
pub fn fill(source: &str, who: &Person, html: bool) -> String {
    let mut out = String::with_capacity(source.len());
    for p in parts(source) {
        match p {
            Part::Text(t) => out.push_str(t),
            Part::Field { raw, key, fallback } => match who.get(key.as_str()) {
                Some(v) if v.is_empty() => out.push_str(fallback),
                Some(v) if html => out.push_str(&escape(v)),
                Some(v) => out.push_str(v),
                None => out.push_str(raw),
            },
        }
    }
    out
}

/// Fields that do not exist, each named once.
pub fn unknown_fields(source: &str, own: &OwnFields) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in parts(source) {
        if let Part::Field { key, .. } = p
            && !VARIABLES.iter().any(|(k, _)| *k == key)
            && !own.has(&key)
            && !out.contains(&key)
        {
            out.push(key);
        }
    }
    out
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Plain text as HTML: paragraphs, line breaks, and web addresses people can press.
pub fn text_to_html(source: &str) -> String {
    let line = |l: &str| {
        l.split(' ')
            .map(|word| {
                if !is_web(word) {
                    return escape(word);
                }
                let url = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
                let tail = &word[url.len()..];
                format!("<a href=\"{u}\">{u}</a>{}", escape(tail), u = escape(url))
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    source
        .replace("\r\n", "\n")
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            format!(
                "<p>{}</p>",
                p.lines().map(line).collect::<Vec<_>>().join("<br>")
            )
        })
        .collect()
}

/// The message as an HTML page, with its personal fields still in place.
pub fn source_html(mode: &str, body: &str) -> String {
    let inner = match mode {
        "html" | "blocks" if body.to_ascii_lowercase().contains("<body") => {
            return body.trim().to_owned();
        }
        "html" | "rich" | "blocks" => body.trim().to_owned(),
        _ => text_to_html(body),
    };
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body style=\"font-family:Arial,sans-serif;font-size:15px;line-height:1.5;color:#1f2937\">{inner}</body></html>"
    )
}

/// Passes every web address of an `<a href="…">` to `f`; its answer, if any, replaces the address.
fn each_link(html: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(found) = lower[at..].find("href=") {
        let value = at + found + 5;
        let in_anchor = lower[..value]
            .rfind('<')
            .is_some_and(|t| lower[t..].starts_with("<a "));
        let quote = lower[value..]
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'');
        let end = quote.and_then(|q| lower[value + 1..].find(q));
        let (Some(len), true) = (end, in_anchor) else {
            out.push_str(&html[at..value]);
            at = value;
            continue;
        };
        out.push_str(&html[at..=value]);
        let raw = &html[value + 1..value + 1 + len];
        let url = raw.trim().replace("&amp;", "&");
        // An address with a personal field in it is different for everyone, so it goes out as it is.
        let swap = if is_web(&url) && !url.contains("{{") {
            f(&url)
        } else {
            None
        };
        out.push_str(&swap.map_or_else(|| raw.to_owned(), |u| escape(&u)));
        at = value + 1 + len;
    }
    out.push_str(&html[at..]);
    out
}

/// The web addresses a message links to, each once, in order. The position is the link's number in tracking.
pub fn links_of(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    each_link(html, |u| {
        if !out.iter().any(|x| x == u) {
            out.push(u.to_owned());
        }
        None
    });
    out
}

/// What an email needs besides its message.
pub struct Wrap<'a> {
    pub preheader: &'a str,
    /// The address each tracked link goes through, by number; None keeps the message's own links.
    pub track: Option<&'a (dyn Fn(usize) -> String + Send + Sync)>,
    pub unsubscribe: &'a str,
    /// The legal lines under every email, as HTML.
    pub legal: &'a str,
    pub pixel: Option<&'a str>,
}

/// The email one person gets.
pub fn render_email(mode: &str, body: &str, who: &Person, wrap: &Wrap) -> String {
    let source = source_html(mode, body);
    let links = links_of(&source);
    let linked = match wrap.track {
        Some(track) => each_link(&source, |u| links.iter().position(|x| x == u).map(track)),
        None => source,
    };
    let mut html = fill(&linked, who, true);
    let mut foot = format!(
        "<p style=\"font-size:12px;color:#6b7280\">You get this because you are in touch with {}. <a href=\"{}\">Unsubscribe</a></p>",
        escape(who.get("organization").map_or("us", String::as_str)),
        escape(wrap.unsubscribe)
    );
    foot.push_str(wrap.legal);
    if let Some(p) = wrap.pixel {
        foot.push_str(&format!(
            "<img src=\"{}\" width=\"1\" height=\"1\" alt=\"\">",
            escape(p)
        ));
    }
    let end = html
        .to_ascii_lowercase()
        .rfind("</body>")
        .unwrap_or(html.len());
    html.insert_str(end, &foot);
    if !wrap.preheader.trim().is_empty() {
        let lower = html.to_ascii_lowercase();
        let start = lower
            .find("<body")
            .and_then(|b| lower[b..].find('>').map(|g| b + g + 1))
            .unwrap_or(0);
        html.insert_str(
            start,
            &format!(
                "<div style=\"display:none;max-height:0;overflow:hidden\">{}</div>",
                escape(&fill(wrap.preheader, who, false))
            ),
        );
    }
    html
}

/// The web addresses of a text that are the same for everyone.
fn addresses(words: &str) -> impl Iterator<Item = &str> {
    crate::social::people::addresses(words).filter(|u| !u.contains("{{"))
}

/// What the message of a campaign links to, each address once. The position is the link's number in tracking.
pub fn message_links(values: &Map<String, Value>) -> Vec<String> {
    let get = |k: &str| text(values, k).unwrap_or_default();
    if get("channel") != "whatsapp" {
        return links_of(&source_html(&get("bodyMode"), &get("body")));
    }
    let (params, buttons) = (get("params"), get("buttonLinks"));
    let mut out: Vec<String> = Vec::new();
    let all = params.lines().flat_map(addresses);
    for u in all.chain(buttons.lines().flat_map(addresses)) {
        if !out.iter().any(|x| x == u) {
            out.push(u.to_owned());
        }
    }
    out
}

/// The values of a WhatsApp template, one per line of the campaign, with their addresses passed to `track`.
pub fn render_params(params: &str, who: &Person, track: impl Fn(&str) -> String) -> String {
    let swap = |line: &str| {
        let mut out = String::new();
        let mut rest = line;
        for url in addresses(line) {
            // Each address comes after the one before it, so it is found in what is left.
            if let Some((before, after)) = rest.split_once(url) {
                out.push_str(before);
                out.push_str(&track(url));
                rest = after;
            }
        }
        out + rest
    };
    params
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| fill(&swap(l), who, false))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A link's address with the campaign's tags, when tagging is on.
pub fn destination(url: &str, campaign: &str, channel: &str, utm: bool) -> String {
    if !utm {
        return url.to_owned();
    }
    let tags = Utm {
        source: channel.to_owned(),
        medium: if channel == "email" {
            "email"
        } else {
            "messaging"
        }
        .into(),
        campaign: Some(crate::links::utm_slug(campaign)),
    };
    tagged(url, &tags, "", None, true)
}

/// The signature of a tracking address ("open" or "click:<number>" of one recipient), as 32 hex letters.
pub fn sign(key: &[u8], org: &str, recipient: &str, what: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    mac.update(format!("campaign:{org}:{recipient}:{what}").as_bytes());
    hex::encode(&mac.finalize().into_bytes()[..16])
}

/// Constant-time check of a tracking signature.
pub fn signed(key: &[u8], org: &str, recipient: &str, what: &str, signature: &str) -> bool {
    let expected = sign(key, org, recipient, what);
    expected.len() == signature.len()
        && expected
            .bytes()
            .zip(signature.bytes())
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// What is wrong with a campaign before it can go out, by field. `now` is checked against the send time.
pub fn problems(
    values: &Map<String, Value>,
    now: i64,
    own: &OwnFields,
) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let get = |k: &str| text(values, k);
    let channel = get("channel").unwrap_or_default();
    if !SENDS.contains(&channel.as_str()) {
        return vec![(
            "channel",
            "Only email and WhatsApp campaigns are sent from here".into(),
        )];
    }
    if get("audience").is_none() {
        out.push(("audience", "Pick the audience it goes to".into()));
    }
    let fields: &[&'static str] = if channel == "email" {
        if get("subject").is_none() {
            out.push(("subject", "Write a subject".into()));
        }
        if get("body").is_none() {
            out.push(("body", "Write the message".into()));
        }
        &["subject", "preheader", "body"]
    } else {
        if get("template").is_none() {
            out.push(("template", "Name the approved template".into()));
        }
        &["params"]
    };
    for f in fields {
        let bad = unknown_fields(&get(f).unwrap_or_default(), own);
        if !bad.is_empty() {
            out.push((
                f,
                format!("There is no personal field called {}", bad.join(", ")),
            ));
        }
    }
    if get("scheduledAt")
        .as_deref()
        .and_then(crate::util::parse_instant)
        .is_some_and(|t| t <= now)
    {
        out.push(("scheduledAt", "Pick a time in the future".into()));
    }
    out
}

/// Lists and people added to or taken out of a campaign by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ByHand {
    /// Audience lists nobody of whom gets it.
    pub exclude: Vec<String>,
    /// Contacts who get it whatever the lists and the message limit say (an opt-out still counts).
    pub include: Vec<String>,
    /// Contacts who do not get it.
    pub leave_out: Vec<String>,
    /// The organization's own kind of email this is, by key; empty for none (`crate::mail_rules`).
    pub kind: String,
}

/// Why a contact cannot be reached on a channel, whatever the campaign.
pub fn unreachable(values: &Map<String, Value>, channel: &str) -> Option<&'static str> {
    if channel == "email" {
        if text(values, "email").is_none() {
            Some("No email address")
        } else if !crate::rules::allows(&list(values, "optedOut"), "marketing") {
            Some("Opted out of marketing email")
        } else {
            None
        }
    } else if text(values, "phone").is_none() {
        Some("No phone number")
    } else if flag(values, "whatsappOptedOut") == Some(true) {
        Some("Opted out of WhatsApp")
    } else {
        None
    }
}

/// Why someone is left out because of the message limit.
pub const CAPPED: &str = "Got enough campaign messages lately";

/// Everyone a campaign is about, each with the reason they are left out, if any. `recent` counts the campaign
/// messages each contact got in the limit's days; `cap` is the limit (0 for none).
pub fn reach<'a>(
    channel: &str,
    people: Vec<&'a RecordView>,
    excluded: &HashSet<String>,
    hand: &ByHand,
    recent: &HashMap<String, i64>,
    cap: i64,
    stops: &Stops,
) -> Vec<(&'a RecordView, Option<&'static str>)> {
    let mut seen: HashSet<String> = HashSet::new();
    people
        .into_iter()
        .map(|c| {
            let forced = hand.include.contains(&c.id);
            let address = if channel == "email" {
                email_key(&text(&c.values, "email").unwrap_or_default())
            } else {
                text(&c.values, "phone")
                    .unwrap_or_default()
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect()
            };
            let why = if hand.leave_out.contains(&c.id) {
                Some("Left out by hand")
            } else if !forced && excluded.contains(&c.id) {
                Some("In an excluded list")
            } else if let Some(why) = unreachable(&c.values, channel) {
                Some(why)
            } else if let Some(why) = do_not_contact::held(stops, &c.values, channel) {
                Some(why)
            } else if seen.contains(&address) {
                Some("Same address as another person")
            } else if !forced && over_cap(recent.get(&c.id).copied(), cap) {
                Some(CAPPED)
            } else {
                None
            };
            if why.is_none() {
                seen.insert(address);
            }
            (c, why)
        })
        .collect()
}

pub fn over_cap(recent: Option<i64>, cap: i64) -> bool {
    cap > 0 && recent.unwrap_or(0) >= cap
}

/// Sending limits of an organization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub quiet_on: bool,
    /// Hours (0 to 23) on the organization's clock; nothing goes out from the first until the second.
    pub quiet_from: u32,
    pub quiet_to: u32,
    /// Minutes ahead of UTC.
    pub offset: i64,
    pub email_per_minute: i64,
    pub whatsapp_per_minute: i64,
    /// Campaign messages one person may get in `cap_days` days; 0 for no limit.
    pub cap: i64,
    pub cap_days: i64,
    /// Where test emails go when nobody is named.
    pub test_addresses: Vec<String>,
    /// Add utm tags to the links of campaign emails.
    pub utm: bool,
    /// Days after a click (or a read WhatsApp message) in which an order, payment or lead counts for the campaign.
    pub attribution_days: i64,
    /// What counts as a result: orders, payments and leads.
    pub conversion_sources: Vec<String>,
    pub version: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quiet_on: true,
            quiet_from: 21,
            quiet_to: 9,
            offset: 330,
            email_per_minute: 60,
            whatsapp_per_minute: 30,
            cap: 0,
            cap_days: 7,
            test_addresses: Vec::new(),
            utm: true,
            attribution_days: 7,
            // An order is usually paid for as well: counting both would count it twice.
            conversion_sources: vec!["orders".into(), "leads".into()],
            version: 0,
        }
    }
}

impl Settings {
    pub fn quiet(&self, now: i64) -> bool {
        self.quiet_on
            && crate::sequences::in_quiet_hours(now, self.quiet_from, self.quiet_to, self.offset)
    }

    pub fn per_minute(&self, channel: &str) -> i64 {
        if channel == "email" {
            self.email_per_minute
        } else {
            self.whatsapp_per_minute
        }
    }

    pub fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if self.quiet_from > 23 {
            out.push(("quietFrom", "Pick an hour from 0 to 23"));
        }
        if self.quiet_to > 23 {
            out.push(("quietTo", "Pick an hour from 0 to 23"));
        }
        if !(-840..=840).contains(&self.offset) {
            out.push(("offset", "Pick a clock from UTC-14 to UTC+14"));
        }
        if !(1..=600).contains(&self.email_per_minute) {
            out.push(("emailPerMinute", "Send 1 to 600 emails a minute"));
        }
        if !(1..=600).contains(&self.whatsapp_per_minute) {
            out.push(("whatsappPerMinute", "Send 1 to 600 messages a minute"));
        }
        if !(0..=100).contains(&self.cap) {
            out.push(("cap", "Use 0 for no limit, or up to 100"));
        }
        if !(1..=90).contains(&self.cap_days) {
            out.push(("capDays", "Count over 1 to 90 days"));
        }
        if !(1..=90).contains(&self.attribution_days) {
            out.push(("attributionDays", "Count results for 1 to 90 days"));
        }
        let known = |s: &String| crate::conversions::SOURCES.iter().any(|(k, _)| k == s);
        if !self.conversion_sources.iter().all(known) {
            out.push(("conversionSources", "Pick orders, payments or leads"));
        }
        if self.test_addresses.len() > MAX_TEST {
            out.push(("testAddresses", "Keep at most 10 test addresses"));
        } else if self
            .test_addresses
            .iter()
            .any(|a| !portal_engine::values::is_email(a))
        {
            out.push((
                "testAddresses",
                "Check the addresses: one is not an email address",
            ));
        }
        out
    }
}

/// The recipient status a Communications message status means, with the time field it fills.
pub fn outcome(message: &str) -> Option<(&'static str, &'static str)> {
    match message {
        "sent" => Some(("sent", "sentAt")),
        "delivered" => Some(("delivered", "deliveredAt")),
        "read" => Some(("delivered", "openedAt")),
        "failed" => Some(("failed", "")),
        "skipped" => Some(("skipped", "")),
        _ => None,
    }
}

/// May a recipient's status move? Forward only: a late "sent" never undoes "delivered", and a message that arrived
/// cannot fail any more.
pub fn moves(from: &str, to: &str) -> bool {
    let rank = |s: &str| match s {
        "pending" => 0,
        "queued" => 1,
        "sent" => 2,
        "failed" | "skipped" => 3,
        _ => 4,
    };
    rank(to) > rank(from)
}

/// Groups of a campaign's people, for lists and counts ("opened" and so on are people, not statuses).
pub const GROUPS: [&str; 13] = [
    "all",
    "waiting",
    "reached",
    "delivered",
    "opened",
    "not-opened",
    "clicked",
    "replied",
    "converted",
    "unsubscribed",
    "failed",
    "skipped",
    "cancelled",
];

pub fn in_group(values: &Map<String, Value>, which: &str) -> bool {
    let status = text(values, "status").unwrap_or_default();
    let reached = status == "sent" || status == "delivered";
    let has = |k: &str| text(values, k).is_some();
    match which {
        "all" => true,
        "waiting" => status == "pending" || status == "queued",
        "reached" => reached,
        "opened" => has("openedAt"),
        "not-opened" => reached && !has("openedAt"),
        "clicked" => has("clickedAt"),
        "replied" => has("repliedAt"),
        "converted" => has("convertedAt"),
        "unsubscribed" => has("unsubscribedAt"),
        other => status == other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mongodb::bson::doc;
    use serde_json::json;

    fn v(x: Value) -> Map<String, Value> {
        x.as_object().unwrap().clone()
    }

    fn contact(id: &str, values: Value) -> RecordView {
        RecordView::from_doc(
            &doc! { "_id": id, "values": mongodb::bson::to_bson(&values).unwrap() },
        )
    }

    fn asha() -> Person {
        person(
            &v(json!({ "name": "Asha <b> Rao", "city": "Pune", "email": "asha@example.com" })),
            "Acme & Co",
            &OwnFields::default(),
        )
    }

    #[test]
    fn fills_personal_fields_with_a_fallback() {
        let p = asha();
        assert_eq!(
            fill(
                "Hi {{ First_Name | there }} of {{company|your team}}, {{city}}{{phone}}",
                &p,
                false
            ),
            "Hi Asha of your team, Pune"
        );
        assert_eq!(fill("{{name}}", &p, true), "Asha &lt;b&gt; Rao");
        assert_eq!(fill("{{age}} {{open", &p, true), "{{age}} {{open");
        let nameless = person(
            &v(json!({ "name": "hello@shop.com" })),
            "Acme",
            &OwnFields::default(),
        );
        assert_eq!(
            fill("Hi {{first_name|there}}", &nameless, false),
            "Hi there"
        );
        assert_eq!(fill("{{last_name}}", &p, false), "Rao");
        assert_eq!(
            unknown_fields("{{age}} {{Age|x}} {{name}} {{}}", &OwnFields::default()),
            vec!["age", ""]
        );
    }

    #[test]
    fn writes_text_as_html_with_links() {
        let html = source_html(
            "text",
            "Hi <you>\nsee https://a.example/x?a=1&b=2.\n\n\n\nBye",
        );
        assert!(html.contains("<p>Hi &lt;you&gt;<br>see <a href=\"https://a.example/x?a=1&amp;b=2\">https://a.example/x?a=1&amp;b=2</a>.</p><p>Bye</p>"), "{html}");
        assert_eq!(links_of(&html), vec!["https://a.example/x?a=1&b=2"]);
        assert_eq!(source_html("html", " <BODY>x</BODY> "), "<BODY>x</BODY>");
        assert!(source_html("rich", "<p>x</p>").contains("<p>x</p></body>"));
    }

    #[test]
    fn finds_and_swaps_only_the_links_people_press() {
        let html = "<link href=\"https://css.example/a.css\"><a class='b' href='https://a.example'>1</a><a href=\"mailto:x@y.z\">2</a><a href=\"https://b.example/{{city}}\">3</a><a href=\"https://a.example\">4</a><a href=broken>5</a><a href=\"https://unclosed";
        assert_eq!(links_of(html), vec!["https://a.example"]);
        let out = each_link(html, |_| Some("https://t/1?a&b".into()));
        assert_eq!(out.matches("https://t/1?a&amp;b").count(), 2, "{out}");
        assert!(out.contains("https://css.example/a.css") && out.ends_with("https://unclosed"));
    }

    #[test]
    fn builds_one_persons_email() {
        let p = asha();
        let track = |i: usize| format!("https://m.example/c/{i}");
        let html = render_email(
            "html",
            "<html><body class=\"x\"><a href=\"https://a.example\">Go {{first_name}}</a></body></html>",
            &p,
            &Wrap {
                preheader: "For {{city}} & you",
                track: Some(&track),
                unsubscribe: "https://m.example/u?e=1&t=2",
                legal: "",
                pixel: Some("https://m.example/o"),
            },
        );
        assert!(html.starts_with("<html><body class=\"x\"><div style=\"display:none;max-height:0;overflow:hidden\">For Pune &amp; you</div>"), "{html}");
        assert!(html.contains("<a href=\"https://m.example/c/0\">Go Asha</a>"));
        assert!(html.contains("in touch with Acme &amp; Co. <a href=\"https://m.example/u?e=1&amp;t=2\">Unsubscribe</a>"));
        assert!(html.ends_with("alt=\"\"></body></html>"));
        let plain = render_email(
            "rich",
            "<a href=\"https://a.example\">x</a>",
            &p,
            &Wrap {
                preheader: " ",
                track: None,
                unsubscribe: "https://m.example/u",
                legal: "",
                pixel: None,
            },
        );
        assert!(plain.contains("href=\"https://a.example\"") && !plain.contains("<img"));
        assert_eq!(
            render_params("{{first_name}}\n\n 20% ", &p, str::to_owned),
            "Asha\n20%"
        );
        let links = "See https://a.example/x, or https://a.example and https://a.example/x.\nhttps://b.example/{{first_name}}";
        assert_eq!(
            render_params(links, &p, |u| format!("<{}>", u.len())),
            "See <19>, or <17> and <19>.\nhttps://b.example/Asha"
        );
        let c = json!({ "channel": "whatsapp", "params": links, "buttonLinks": "https://c.example/\nhttps://a.example" });
        assert_eq!(
            message_links(c.as_object().unwrap()),
            [
                "https://a.example/x",
                "https://a.example",
                "https://c.example/"
            ]
        );
    }

    #[test]
    fn tags_links_and_signs_addresses() {
        assert_eq!(
            destination("https://a.example/", "Big Sale", "email", false),
            "https://a.example/"
        );
        let to = destination("https://a.example/", "Big Sale", "email", true);
        assert!(
            to.contains("utm_source=email") && to.contains("utm_campaign="),
            "{to}"
        );
        assert!(!to.contains("dl="));
        let s = sign(b"k", "acme", "r1", "open");
        assert_eq!(s.len(), 32);
        assert!(signed(b"k", "acme", "r1", "open", &s));
        assert!(!signed(b"k", "acme", "r2", "open", &s));
        assert!(!signed(b"k", "other", "r1", "open", &s));
        assert!(!signed(b"k", "acme", "r1", "click:0", &s));
        assert!(!signed(b"k", "acme", "r1", "open", "short"));
    }

    #[test]
    fn says_what_a_campaign_still_needs() {
        let now = crate::util::parse_instant("2026-12-18T10:00:00Z").unwrap();
        let keys = |x: Value| {
            problems(&v(x), now, &OwnFields::default())
                .into_iter()
                .map(|(k, _)| k)
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(json!({ "channel": "events" })), vec!["channel"]);
        assert_eq!(
            keys(json!({ "channel": "email", "scheduledAt": "2026-12-18T09:00:00Z" })),
            vec!["audience", "subject", "body", "scheduledAt"]
        );
        assert_eq!(
            keys(json!({ "channel": "whatsapp", "audience": "a", "params": "{{age}}" })),
            vec!["template", "params"]
        );
        assert!(keys(json!({ "channel": "email", "audience": "a", "subject": "s", "body": "b", "scheduledAt": "2026-12-19T09:00:00Z" })).is_empty());
    }

    #[test]
    fn leaves_people_out_for_a_reason() {
        let all = [
            contact("a", json!({ "email": "a@example.com", "phone": "+91 98" })),
            contact("b", json!({ "email": "A@example.com", "phone": "+9198" })),
            contact("c", json!({ "name": "No address" })),
            contact(
                "d",
                json!({ "email": "d@example.com", "optedOut": ["marketing"], "phone": "1", "whatsappOptedOut": true }),
            ),
            contact("e", json!({ "email": "e@example.com" })),
            contact("f", json!({ "email": "f@example.com" })),
            contact("g", json!({ "email": "g@example.com" })),
            contact("h", json!({ "email": "h@example.com" })),
        ];
        let hand = ByHand {
            exclude: vec![],
            include: vec!["f".into(), "d".into()],
            leave_out: vec!["e".into()],
            kind: String::new(),
        };
        let excluded: HashSet<String> = ["f".to_owned(), "g".to_owned()].into();
        let recent = HashMap::from([("h".to_owned(), 2), ("f".to_owned(), 9)]);
        let why = |channel: &str, cap: i64| -> Vec<Option<&str>> {
            reach(
                channel,
                all.iter().collect(),
                &excluded,
                &hand,
                &recent,
                cap,
                &Stops::new(),
            )
            .into_iter()
            .map(|(_, w)| w)
            .collect()
        };
        assert_eq!(
            why("email", 2),
            vec![
                None,
                Some("Same address as another person"),
                Some("No email address"),
                Some("Opted out of marketing email"),
                Some("Left out by hand"),
                None,
                Some("In an excluded list"),
                Some(CAPPED),
            ]
        );
        let whatsapp = why("whatsapp", 0);
        assert_eq!(whatsapp[1], Some("Same address as another person"));
        assert_eq!(whatsapp[2], Some("No phone number"));
        assert_eq!(whatsapp[3], Some("Opted out of WhatsApp"));
        assert!(over_cap(Some(3), 3) && !over_cap(None, 3) && !over_cap(Some(9), 0));
    }

    #[test]
    fn checks_the_limits() {
        assert!(Settings::default().problems().is_empty());
        let bad = Settings {
            quiet_from: 24,
            quiet_to: 99,
            offset: 900,
            email_per_minute: 0,
            whatsapp_per_minute: 601,
            cap: -1,
            cap_days: 0,
            attribution_days: 0,
            conversion_sources: vec!["visits".into()],
            test_addresses: vec!["nope".into()],
            ..Settings::default()
        };
        assert_eq!(bad.problems().len(), 10);
        let many = Settings {
            test_addresses: vec!["a@example.com".into(); 11],
            ..Settings::default()
        };
        assert_eq!(
            many.problems(),
            vec![("testAddresses", "Keep at most 10 test addresses")]
        );
        let s = Settings::default();
        let at = |t: &str| crate::util::parse_instant(t).unwrap();
        assert!(s.quiet(at("2026-12-18T18:00:00Z")));
        assert!(!s.quiet(at("2026-12-18T06:00:00Z")));
        assert_eq!((s.per_minute("email"), s.per_minute("whatsapp")), (60, 30));
    }

    #[test]
    fn statuses_only_move_forward() {
        assert!(
            moves("pending", "queued") && moves("queued", "failed") && moves("sent", "delivered")
        );
        assert!(
            !moves("delivered", "sent")
                && !moves("delivered", "failed")
                && !moves("failed", "sent")
                && !moves("cancelled", "sent")
        );
        assert_eq!(outcome("read"), Some(("delivered", "openedAt")));
        assert_eq!(outcome("delivered"), Some(("delivered", "deliveredAt")));
        assert_eq!(outcome("sent"), Some(("sent", "sentAt")));
        assert_eq!(outcome("failed"), Some(("failed", "")));
        assert_eq!(outcome("skipped"), Some(("skipped", "")));
        assert_eq!(outcome("held"), None);
    }

    #[test]
    fn groups_people_by_what_happened() {
        let r = v(json!({ "status": "delivered", "clickedAt": "x" }));
        for (g, yes) in [
            ("all", true),
            ("waiting", false),
            ("reached", true),
            ("delivered", true),
            ("opened", false),
            ("not-opened", true),
            ("clicked", true),
            ("unsubscribed", false),
            ("failed", false),
        ] {
            assert_eq!(in_group(&r, g), yes, "{g}");
        }
        assert!(in_group(&v(json!({ "status": "queued" })), "waiting"));
    }
}
