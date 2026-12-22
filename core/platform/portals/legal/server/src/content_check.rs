//! The automatic check of listing text, before it is published: a phone number, an email address, a link to another
//! site, a way to pay outside the platform, or a word the organization does not allow. What the rules find is a
//! warning, not a ban: the app shows it to the person who writes the listing, and a check that found something is kept
//! here so the team can see what was warned. When the organization switches it on, the AI reads the text as well, for
//! what rules cannot see (a number spelled out in a way no rule knows).
//!
//! The same check answers the apps (`POST /api/legal/v1/content/check`, a key with the reports scope), the team
//! (`POST /api/o/{org}/legal/content-check`) and the AI apps (`check_listing_text`).

use crate::routes::viewer;
use crate::settings::{self, Settings};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "content-checks";
/// The longest text one check reads.
pub const TEXT_MAX: usize = 20_000;
const FLAGS_MAX: usize = 30;
const EXCERPT: usize = 400;

pub const SYSTEM: &str = "legal.content-check.system";
pub const USER: &str = "legal.content-check.user";

/// Words nobody wants in a listing; an organization adds its own in Legal settings.
const DEFAULT_WORDS: [&str; 12] = [
    "fuck",
    "fucking",
    "shit",
    "bitch",
    "bastard",
    "asshole",
    "dick",
    "cunt",
    "slut",
    "whore",
    "motherfucker",
    "bullshit",
];
/// Ways to be paid that do not go through the platform.
const PAYMENT_WORDS: [&str; 16] = [
    "gpay",
    "google pay",
    "phonepe",
    "paytm",
    "bhim",
    "upi id",
    "upi",
    "venmo",
    "cashapp",
    "cash app",
    "paypal",
    "western union",
    "bitcoin",
    "crypto",
    "bank transfer",
    "account number",
];
/// The endings of an address on the web that people write without "http".
const TLDS: [&str; 30] = [
    "com", "net", "org", "in", "io", "co", "me", "app", "link", "shop", "store", "info", "biz",
    "xyz", "ly", "to", "gl", "be", "us", "uk", "ai", "dev", "site", "online", "club", "live",
    "page", "tv", "cc", "ws",
];
const DIGIT_WORDS: [&str; 10] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];

/// What the check found, and why it is a problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    /// phone, email, link, payment, word or ai.
    pub kind: String,
    /// The part of the text it found.
    pub found: String,
    pub message: String,
}

fn flag(kind: &str, found: &str, message: &str) -> Flag {
    Flag {
        kind: kind.into(),
        found: found.chars().take(80).collect(),
        message: message.into(),
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// Whether `word` (one word or a phrase) is in `hay` as itself, not inside a longer word.
fn has_word(hay: &str, word: &str) -> bool {
    let (word, mut from) = (word.trim(), 0);
    if word.is_empty() {
        return false;
    }
    while let Some(at) = hay[from..].find(word) {
        let (start, end) = (from + at, from + at + word.len());
        let before = hay[..start].chars().next_back().is_none_or(|c| !is_word(c));
        let after = hay[end..].chars().next().is_none_or(|c| !is_word(c));
        if before && after {
            return true;
        }
        from = start + word.chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// People write "name (at) mail (dot) com" to get round a rule.
fn plain(text: &str) -> String {
    let mut out = text.to_lowercase();
    for (from, to) in [
        (" (at) ", "@"),
        (" [at] ", "@"),
        (" (dot) ", "."),
        (" [dot] ", "."),
        ("(at)", "@"),
        ("[at]", "@"),
        ("(dot)", "."),
        ("[dot]", "."),
    ] {
        out = out.replace(from, to);
    }
    out
}

/// Every run of digits (with spaces, dashes, dots and brackets between them) of at least ten digits, or eight after a
/// plus: a phone number. A date such as 2026-12-31 has eight and is none.
fn phones(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let (mut found, mut i) = (Vec::new(), 0);
    while i < chars.len() {
        if !chars[i].is_ascii_digit()
            && !(chars[i] == '+' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            i += 1;
            continue;
        }
        let (start, plus) = (i, chars[i] == '+');
        let (mut digits, mut last) = (0, i);
        while i < chars.len() {
            match chars[i] {
                c if c.is_ascii_digit() => {
                    digits += 1;
                    last = i;
                }
                ' ' | '-' | '.' | '(' | ')' | '+' => {}
                _ => break,
            }
            i += 1;
        }
        if digits >= if plus { 8 } else { 10 } {
            found.push(
                chars[start..=last]
                    .iter()
                    .collect::<String>()
                    .trim()
                    .to_owned(),
            );
        }
    }
    found
}

/// Seven number words in a row ("nine eight seven ...").
fn spelled(text: &str) -> Option<String> {
    let mut run: Vec<&str> = Vec::new();
    for token in text
        .split(|c: char| !c.is_alphabetic())
        .filter(|t| !t.is_empty())
    {
        if DIGIT_WORDS.contains(&token) {
            run.push(token);
            if run.len() >= 7 {
                return Some(run.join(" "));
            }
        } else {
            run.clear();
        }
    }
    None
}

/// Words that sit next to an `@`: an email address when its domain has a dot, a payment handle (`name@bank`) when not.
fn at_signs(text: &str) -> Vec<Flag> {
    let mut out = Vec::new();
    for token in text.split(char::is_whitespace) {
        let token = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '@');
        let Some((left, right)) = token.split_once('@') else {
            continue;
        };
        let name = |c: char| c.is_alphanumeric() || "._%+-".contains(c);
        let (left, right) = (
            left.trim_start_matches(|c| !name(c)),
            right.split('@').next().unwrap_or_default(),
        );
        if left.is_empty()
            || right.is_empty()
            || !left.chars().all(name)
            || !right.chars().all(name)
        {
            continue;
        }
        let domain = right.trim_end_matches('.');
        let tld = domain.rsplit('.').next().unwrap_or_default();
        if domain.contains('.') && tld.len() >= 2 && tld.chars().all(char::is_alphabetic) {
            out.push(flag(
                "email",
                &format!("{left}@{domain}"),
                "This looks like an email address.",
            ));
        } else {
            out.push(flag(
                "payment",
                &format!("{left}@{right}"),
                "This looks like a payment handle.",
            ));
        }
    }
    out
}

/// A host the organization says is fine: the domain itself or anything under it.
fn allowed(host: &str, domains: &[String]) -> bool {
    domains.iter().any(|d| {
        let d = d.trim().to_lowercase();
        let d = d.trim_start_matches("www.");
        !d.is_empty() && (host == d || host.ends_with(&format!(".{d}")))
    })
}

fn links(text: &str, domains: &[String]) -> Vec<Flag> {
    let mut out = Vec::new();
    for token in text.split(char::is_whitespace) {
        if token.contains('@') {
            continue;
        }
        let token = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '/');
        let rest = token.split_once("://").map_or(token, |(_, r)| r);
        let host = rest
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .trim_start_matches("www.");
        let labels: Vec<&str> = host.split('.').collect();
        let shaped = labels.len() >= 2
            && labels
                .iter()
                .all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'));
        let web = token.contains("://")
            || token.starts_with("www.")
            || labels.last().is_some_and(|t| TLDS.contains(t));
        if shaped && web && !allowed(host, domains) {
            out.push(flag(
                "link",
                host,
                "This looks like a link to another site.",
            ));
        }
    }
    out
}

/// What the rules find in `text`, each once, in the order it is written about.
pub fn scan(text: &str, settings: &Settings) -> Vec<Flag> {
    let text = plain(text);
    let mut all = Vec::new();
    for number in phones(&text) {
        all.push(flag("phone", &number, "This looks like a phone number."));
    }
    if let Some(words) = spelled(&text) {
        all.push(flag(
            "phone",
            &words,
            "This looks like a phone number written in words.",
        ));
    }
    all.extend(at_signs(&text));
    all.extend(links(&text, &settings.allowed_domains));
    for word in PAYMENT_WORDS {
        if has_word(&text, word) {
            all.push(flag(
                "payment",
                word,
                "This looks like a way to pay outside the platform.",
            ));
        }
    }
    let blocked = DEFAULT_WORDS.iter().map(|w| (*w).to_owned()).chain(
        settings
            .blocked_words
            .iter()
            .map(|w| w.trim().to_lowercase()),
    );
    for word in blocked {
        if has_word(&text, &word) {
            all.push(flag("word", &word, "This word is not allowed here."));
        }
    }
    let mut seen: Vec<(String, String)> = Vec::new();
    all.retain(|f| {
        let key = (f.kind.clone(), f.found.to_lowercase());
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    all.truncate(FLAGS_MAX);
    all
}

/// The prompts of the second look; the organization may change their words.
pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(
            SYSTEM,
            "Content check: rules",
            "You check the text of a listing before it is published. Say whether it tries to move people off the platform \
             (a phone number, an email address, a link, a social media name or a way to pay that is written in a way a simple \
             rule would miss, such as numbers in words or letters spaced out), or whether it holds abuse, hate or a scam. \
             Use only the text. Do not guess. Answer in the form you are given.",
        ),
        PromptDef::user(USER, "Content check: text", "The listing text:\n\n{{text}}")
            .require(&["text"]),
    ]
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Look {
    /// True when the text should not be published as it is.
    concern: bool,
    /// What is wrong, in a few plain words each. Empty when nothing is.
    reasons: Vec<String>,
}

/// The text to check, and who asks.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct CheckInput {
    /// The text of the listing: its title, description and anything else people read.
    pub text: String,
    /// What the text belongs to (a listing's name or number), to find the check again.
    pub subject: String,
}

/// Checks `text` and keeps what was found. `source` is `app`, `person` or `assistant`.
pub async fn check(
    records: &Records,
    org: &str,
    by: &str,
    source: &str,
    input: &CheckInput,
) -> ApiResult<Value> {
    let text = input.text.trim();
    if text.is_empty() {
        return Err(ApiError::invalid(
            [("text".to_owned(), "Enter the text to check".to_owned())]
                .into_iter()
                .collect(),
        ));
    }
    if text.chars().count() > TEXT_MAX {
        return Err(ApiError::invalid(
            [(
                "text".to_owned(),
                format!("Use at most {TEXT_MAX} characters"),
            )]
            .into_iter()
            .collect(),
        ));
    }
    let rules = settings::read(records, org).await?;
    let mut flags = scan(text, &rules);
    let mut ai = json!({ "state": "off" });
    if rules.check_with_ai {
        let ask = AiAsk::new(USER).system(SYSTEM).var("text", text).by(by);
        ai = match records.ai().ask_json::<Look>(org, ask).await {
            Ok(look) => {
                if look.concern {
                    let why = look
                        .reasons
                        .iter()
                        .map(|r| r.trim())
                        .filter(|r| !r.is_empty())
                        .collect::<Vec<_>>()
                        .join(". ");
                    let why = if why.is_empty() {
                        "The AI found something it would not publish.".to_owned()
                    } else {
                        why
                    };
                    flags.push(flag("ai", "", &why.chars().take(300).collect::<String>()));
                }
                json!({ "state": if look.concern { "concern" } else { "clear" } })
            }
            Err(e) => json!({ "state": "unavailable", "error": e.message }),
        };
    }
    let decision = if flags.is_empty() { "clear" } else { "warn" };
    let mut answer =
        json!({ "decision": decision, "ok": flags.is_empty(), "flags": flags, "ai": ai });
    if !flags.is_empty() {
        let mut values = Map::new();
        let subject: String = input.subject.trim().chars().take(200).collect();
        values.insert(
            "subject".into(),
            json!(if subject.is_empty() {
                "A pasted text".to_owned()
            } else {
                subject
            }),
        );
        values.insert(
            "excerpt".into(),
            json!(text.chars().take(EXCERPT).collect::<String>()),
        );
        values.insert("decision".into(), json!(decision));
        values.insert("flags".into(), json!(json!(flags).to_string()));
        values.insert("flagCount".into(), json!(flags.len()));
        values.insert("origin".into(), json!(source));
        values.insert("checkedBy".into(), json!(by));
        values.insert("ai".into(), ai["state"].clone());
        let kept = records
            .create(org, MODULE, &values, None, &Actor::person(by))
            .await?;
        answer["id"] = json!(kept.id);
    }
    Ok(answer)
}

/// A person of the team tries a text.
pub async fn staff(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CheckInput>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    Ok(Json(
        check(&state.records, &org, &by, "person", &input).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<String> {
        scan(text, &Settings::default())
            .iter()
            .map(|f| format!("{}:{}", f.kind, f.found))
            .collect()
    }

    #[test]
    fn a_plain_listing_is_clear() {
        assert!(kinds("Quiet room near the station, 2 beds, 12 Jan to 31 Dec 2026. Price 1,500 per night, rated 4.8.").is_empty());
        assert!(kinds("Open 2026-12-31 from 9.30 to 18.00, call us through the app").is_empty());
        assert!(kinds("Mr.Smith met Dr. Rao e.g. on Monday.").is_empty());
    }

    #[test]
    fn phone_numbers_are_found_however_they_are_written() {
        assert_eq!(kinds("Call 98765 43210 now"), ["phone:98765 43210"]);
        assert_eq!(kinds("ring +91-98765-43210."), ["phone:+91-98765-43210"]);
        assert_eq!(kinds("call 020 2552 1234 ext"), ["phone:020 2552 1234"]);
        assert_eq!(kinds("+44 7911 1234"), ["phone:+44 7911 1234"]);
        assert_eq!(
            kinds("nine eight seven six five four three two one zero"),
            ["phone:nine eight seven six five four three"]
        );
        assert!(kinds("one two three four five six").is_empty());
    }

    #[test]
    fn addresses_handles_and_links_are_told_apart() {
        assert_eq!(
            kinds("mail asha.rao@shop.in please"),
            ["email:asha.rao@shop.in"]
        );
        assert_eq!(
            kinds("write to asha (at) shop (dot) in"),
            ["email:asha@shop.in"]
        );
        assert_eq!(kinds("pay asha@okbank"), ["payment:asha@okbank"]);
        assert_eq!(
            kinds("see https://example.com/room?id=3 for more"),
            ["link:example.com"]
        );
        assert_eq!(
            kinds("see www.example.org or bit.ly/abc"),
            ["link:example.org", "link:bit.ly"]
        );
        assert!(kinds("@ alone, and a@, and @b").is_empty());
    }

    #[test]
    fn the_organization_decides_which_sites_and_words_are_fine() {
        let mine = Settings {
            allowed_domains: vec!["Shop.in".into(), " ".into()],
            blocked_words: vec!["Cash only".into(), "".into()],
            ..Settings::default()
        };
        let found = |t: &str| -> Vec<String> {
            scan(t, &mine)
                .iter()
                .map(|f| format!("{}:{}", f.kind, f.found))
                .collect()
        };
        assert!(found("see https://www.shop.in/a and https://pay.shop.in").is_empty());
        assert_eq!(found("see shopping.in"), ["link:shopping.in"]);
        assert_eq!(found("CASH ONLY, no refunds"), ["word:cash only"]);
        assert!(found("cashonly").is_empty());
    }

    #[test]
    fn payment_words_and_bad_words_count_only_as_whole_words() {
        assert_eq!(
            kinds("send it by GPay or Google Pay"),
            ["payment:gpay", "payment:google pay"]
        );
        assert!(kinds("a upiary and shitake").is_empty());
        assert_eq!(kinds("what the FUCK"), ["word:fuck"]);
        assert_eq!(kinds("fuck fuck FUCK").len(), 1);
    }
}
