//! The outside sources the external quality checks read: the lead's website, a maps listing, and the public profile.
//!
//! Places and web pages come from the search provider the organization connected in Integrations
//! (`portal_engine::lookups`); without one, from the server's own Serper key (`CRM_SERPER_API_KEY`) when it has one.
//! A profile comes from a social-profile provider (`CRM_SOCIAL_PROVIDER_URL`, which answers
//! `{ name, followers, lastPostAt, url }` for `?profile=<link>`), else from what the web search shows of it. A provider
//! that is not set up, refuses, is rate limited or fails answers a diagnostic, never an outcome: API trouble is never
//! counted against a lead.

use portal_engine::lookups::{Lookup, PLACES, WEB};
use portal_engine::records::Records;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;

/// Diagnostic codes. The first group is API trouble (the provider's fault); the rest are about the evidence.
pub const API_RESTRICTED: &str = "API_RESTRICTED";
pub const PERMISSION_MISSING: &str = "PERMISSION_MISSING";
pub const TOKEN_EXPIRED: &str = "TOKEN_EXPIRED";
pub const RATE_LIMITED: &str = "RATE_LIMITED";
pub const TEMPORARY_ERROR: &str = "TEMPORARY_ERROR";
pub const REAUTHORIZATION_REQUIRED: &str = "REAUTHORIZATION_REQUIRED";
pub const INSUFFICIENT_EVIDENCE: &str = "INSUFFICIENT_EVIDENCE";
pub const CONFLICTING_EVIDENCE: &str = "CONFLICTING_EVIDENCE";
pub const UNVERIFIABLE_PROFILE: &str = "UNVERIFIABLE_PROFILE";

pub const API_TROUBLE: [&str; 6] = [
    API_RESTRICTED,
    PERMISSION_MISSING,
    TOKEN_EXPIRED,
    RATE_LIMITED,
    TEMPORARY_ERROR,
    REAUTHORIZATION_REQUIRED,
];

/// Whether a diagnostic code is API trouble (shown apart, never counted against the lead).
pub fn is_api_trouble(code: &str) -> bool {
    API_TROUBLE.contains(&code)
}

/// Something a check could not decide, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub code: &'static str,
    pub provider: &'static str,
    pub check: String,
    pub item: String,
    pub message: String,
    pub api: bool,
    pub at: String,
}

/// A provider refused or failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Trouble {
    pub code: &'static str,
    pub message: String,
}

impl Trouble {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// The diagnostic code for an HTTP status a provider answered with.
pub fn code_for_status(status: u16) -> &'static str {
    match status {
        401 => TOKEN_EXPIRED,
        403 => PERMISSION_MISSING,
        404 | 410 => UNVERIFIABLE_PROFILE,
        429 => RATE_LIMITED,
        400..=499 => API_RESTRICTED,
        _ => TEMPORARY_ERROR,
    }
}

/// Where the providers are. Built from the environment; tests point them at local mocks.
#[derive(Debug, Clone, Default)]
pub struct Providers {
    pub serper_url: String,
    pub serper_key: Option<String>,
    pub social_url: Option<String>,
    pub social_key: Option<String>,
    /// The web-search endpoint lead discovery reads (Serper search, `CRM_SERPER_SEARCH_URL`); same key as the maps.
    pub search_url: String,
    /// The SMTP email verifier (a self-hosted Reacher, `REACHER_INTERNAL_URL`); None: DNS-only checks.
    pub reacher_url: Option<String>,
    /// The header secret Reacher expects (`REACHER_HEADER_SECRET`, sent as `x-reacher-secret`).
    pub reacher_secret: Option<String>,
}

impl Providers {
    pub fn from_env() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Self {
            serper_url: var("CRM_SERPER_URL")
                .unwrap_or_else(|| "https://google.serper.dev/places".into()),
            serper_key: var("CRM_SERPER_API_KEY"),
            social_url: var("CRM_SOCIAL_PROVIDER_URL"),
            social_key: var("CRM_SOCIAL_PROVIDER_KEY"),
            search_url: var("CRM_SERPER_SEARCH_URL")
                .unwrap_or_else(|| "https://google.serper.dev/search".into()),
            reacher_url: var("REACHER_INTERNAL_URL"),
            reacher_secret: var("REACHER_HEADER_SECRET"),
        }
    }
}

/// What the organization connected in Integrations.
struct Connected {
    records: Records,
    org: String,
    kinds: BTreeSet<String>,
}

/// The client (and DNS endpoint) and the providers the external checks use.
pub struct Outside<'a> {
    pub crm: &'a crate::Crm,
    pub http: &'a reqwest::Client,
    pub providers: Providers,
    connected: Option<Connected>,
}

impl<'a> Outside<'a> {
    pub async fn of(crm: &'a crate::Crm, records: &Records, org: &str) -> Self {
        Self {
            connected: Some(Connected {
                records: records.clone(),
                org: org.to_owned(),
                kinds: records.lookups().available(org).await,
            }),
            ..Self::with(crm, crm.providers())
        }
    }

    /// [`Outside::of`] when the outside checks are wanted.
    pub async fn when(
        wanted: bool,
        crm: &'a crate::Crm,
        records: &Records,
        org: &str,
    ) -> Option<Self> {
        if wanted {
            Some(Self::of(crm, records, org).await)
        } else {
            None
        }
    }

    /// The server's own providers only.
    pub fn with(crm: &'a crate::Crm, providers: Providers) -> Self {
        Self {
            crm,
            http: &crm.http,
            providers,
            connected: None,
        }
    }

    /// The organization's own connection for this kind of question.
    fn own(&self, kind: &str) -> Option<&Connected> {
        self.connected.as_ref().filter(|c| c.kinds.contains(kind))
    }

    /// Whether anyone answers places and web searches here.
    pub fn searches(&self) -> bool {
        self.providers.serper_key.is_some()
            || (self.own(PLACES).is_some() && self.own(WEB).is_some())
    }

    /// Places (`places`) or pages (`web`) for a query, in the shape of `portal_engine::lookups`.
    pub async fn find(&self, kind: &str, query: &str, limit: usize) -> Result<Vec<Value>, Trouble> {
        let l = Lookup::new(kind, query);
        let body = json!({ "q": query, "num": limit });
        self.ask(kind, l, body, limit).await
    }

    /// Places around a point, over this many metres: `lat` and `lng` say where each is. The provider ranks by the
    /// map it is shown and may name some beyond it.
    pub async fn around(
        &self,
        query: &str,
        limit: usize,
        (lat, lng, metres): (f64, f64, f64),
        page: u32,
    ) -> Result<Vec<Value>, Trouble> {
        let l = Lookup::new(PLACES, query).near(lat, lng, metres).page(page);
        let zoom = (40_000_000.0 / metres.max(50.0)).log2().clamp(3.0, 20.0);
        let ll = format!("@{lat:.6},{lng:.6},{zoom:.0}z");
        let body = json!({ "q": query, "num": limit, "ll": ll, "page": page });
        self.ask(PLACES, l, body, limit).await
    }

    async fn ask(
        &self,
        kind: &str,
        l: Lookup,
        body: Value,
        limit: usize,
    ) -> Result<Vec<Value>, Trouble> {
        if let Some(c) = self.own(kind) {
            let l = l.limit(u32::try_from(limit).unwrap_or(10));
            return match c.records.lookups().ask(&c.org, l).await {
                Ok(v) => Ok(v["items"].as_array().cloned().unwrap_or_default()),
                Err(e) => Err(Trouble::new(
                    e.http.map_or(TEMPORARY_ERROR, code_for_status),
                    e.message,
                )),
            };
        }
        let Some(key) = self.providers.serper_key.as_deref() else {
            return Err(Trouble::new(
                PERMISSION_MISSING,
                "Connect a web search provider in Integrations to run this check.",
            ));
        };
        let (url, list) = if kind == PLACES {
            (&self.providers.serper_url, "places")
        } else {
            (&self.providers.search_url, "organic")
        };
        let res = self
            .http
            .post(url)
            .header("X-API-KEY", key)
            .json(&body)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| {
                Trouble::new(TEMPORARY_ERROR, format!("The search did not answer ({e})."))
            })?;
        let status = res.status().as_u16();
        if status >= 400 {
            return Err(Trouble::new(
                code_for_status(status),
                format!("The search answered {status}."),
            ));
        }
        let body: Value = res.json().await.map_err(|_| {
            Trouble::new(TEMPORARY_ERROR, "The search answered something unreadable.")
        })?;
        let mut items = body[list].as_array().cloned().unwrap_or_default();
        items.truncate(limit);
        for p in &mut items {
            for (k, long) in [("lat", "latitude"), ("lng", "longitude")] {
                if p[k].is_null() && p[long].is_number() {
                    p[k] = p[long].clone();
                }
            }
            if let Some(cid) = p["cid"].as_str() {
                p["url"] = json!(format!("https://maps.google.com/?cid={cid}"));
            }
        }
        Ok(items)
    }
}

// ---- Website ----

/// What the website answered: the page title (Open Graph first), or None when it did not answer with a page.
pub async fn website(http: &reqwest::Client, url: &str) -> Result<Option<String>, Trouble> {
    let url = if url.starts_with("http://") || url.starts_with("https://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    };
    let res = match http.get(&url).timeout(Duration::from_secs(8)).send().await {
        Ok(r) => r,
        // Unreachable is an outcome for a website (it did not answer), not API trouble.
        Err(_) => return Ok(None),
    };
    if res.status().as_u16() >= 400 {
        return Ok(None);
    }
    let body = res.text().await.unwrap_or_default();
    Ok(Some(page_title(&body).unwrap_or_default()))
}

/// `og:title`, else `<title>`, trimmed to 120 characters.
pub fn page_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let og = lower.find("property=\"og:title\"").and_then(|at| {
        let tag_start = lower[..at].rfind('<')?;
        let tag_end = at + lower[at..].find('>')?;
        let tag = &html[tag_start..tag_end];
        let c = tag.to_ascii_lowercase().find("content=\"")? + 9;
        let end = tag[c..].find('"')?;
        Some(tag[c..c + end].to_owned())
    });
    let title = og.or_else(|| {
        let s = lower.find("<title")?;
        let open = s + lower[s..].find('>')? + 1;
        let close = open + lower[open..].find("</title>")?;
        Some(html[open..close].to_owned())
    })?;
    let t: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then(|| t.chars().take(120).collect())
}

// ---- Maps listing ----

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub title: String,
    pub address: String,
    pub rating: Option<f64>,
    pub reviews: Option<i64>,
    pub url: String,
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_owned)
        .collect()
}

/// Whether a listing's title matches the lead's name: at least 60% of the name's words (of 3 letters or more) are in
/// it. A name with no such word matches on equality.
pub fn names_match(name: &str, title: &str) -> bool {
    let want = words(name);
    if want.is_empty() {
        return name.trim().eq_ignore_ascii_case(title.trim());
    }
    let have = words(title);
    let hits = want.iter().filter(|w| have.contains(w)).count();
    hits * 10 >= want.len() * 6
}

/// The maps listing matching `name` in `city`: Ok(None) when the search found none.
pub async fn maps_listing(
    out: &Outside<'_>,
    name: &str,
    city: &str,
) -> Result<Option<Listing>, Trouble> {
    let q = if city.is_empty() {
        name.to_owned()
    } else {
        format!("{name} {city}")
    };
    Ok(pick_listing(name, &out.find(PLACES, &q, 10).await?))
}

/// The first place whose title matches the name.
pub fn pick_listing(name: &str, places: &[Value]) -> Option<Listing> {
    places.iter().find_map(|p| {
        let title = p.get("title")?.as_str()?.to_owned();
        if !names_match(name, &title) {
            return None;
        }
        Some(Listing {
            address: p
                .get("address")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            rating: p.get("rating").and_then(Value::as_f64),
            reviews: p
                .get("ratingCount")
                .or_else(|| p.get("reviews"))
                .and_then(Value::as_i64),
            url: p
                .get("url")
                .and_then(Value::as_str)
                .or_else(|| p.get("website").and_then(Value::as_str))
                .unwrap_or_default()
                .to_owned(),
            title,
        })
    })
}

// ---- Social profile ----

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub followers: Option<i64>,
    pub last_post_at: Option<String>,
    pub url: String,
}

/// A link without its scheme, `www.`, query and closing slash: `instagram.com/bluecafe`.
fn bare_link(link: &str) -> String {
    let l = link.trim().to_lowercase();
    let l = l
        .strip_prefix("https://")
        .or_else(|| l.strip_prefix("http://"))
        .unwrap_or(&l);
    let l = l.strip_prefix("www.").unwrap_or(l);
    l.split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_owned()
}

/// "12.5K Followers" in a text → 12500.
pub fn followers_in(text: &str) -> Option<i64> {
    let re =
        regex::Regex::new(r"(?i)(\d[\d,]*(?:\.\d+)?)\s*([KMB])?\+?\s+(?:followers|subscribers)\b")
            .expect("followers pattern");
    let m = re.captures(text)?;
    let n: f64 = m[1].replace(',', "").parse().ok()?;
    let times = match m.get(2).map(|s| s.as_str().to_ascii_uppercase()).as_deref() {
        Some("K") => 1e3,
        Some("M") => 1e6,
        Some("B") => 1e9,
        _ => 1.0,
    };
    #[allow(clippy::cast_possible_truncation)]
    Some((n * times).round() as i64)
}

/// A profile as the web search shows it: its own page among the results, with the follower count the result names.
pub fn pick_profile(link: &str, pages: &[Value]) -> Option<Profile> {
    let want = bare_link(link);
    let page = pages
        .iter()
        .find(|p| p["link"].as_str().is_some_and(|l| bare_link(l) == want))?;
    let (title, snippet) = (
        page["title"].as_str().unwrap_or_default(),
        page["snippet"].as_str().unwrap_or_default(),
    );
    Some(Profile {
        name: crate::research::discovery::social_name(title),
        followers: followers_in(snippet).or_else(|| followers_in(title)),
        last_post_at: None,
        url: link.to_owned(),
    })
}

pub async fn social_profile(out: &Outside<'_>, link: &str) -> Result<Profile, Trouble> {
    let Some(url) = out.providers.social_url.as_deref() else {
        let pages = out.find(WEB, &bare_link(link), 10).await?;
        return pick_profile(link, &pages).ok_or_else(|| {
            Trouble::new(
                UNVERIFIABLE_PROFILE,
                "The web search does not show this profile.",
            )
        });
    };
    let mut req = out
        .http
        .get(url)
        .query(&[("profile", link)])
        .timeout(Duration::from_secs(10));
    if let Some(k) = out.providers.social_key.as_deref() {
        req = req.bearer_auth(k);
    }
    let res = req.send().await.map_err(|e| {
        Trouble::new(
            TEMPORARY_ERROR,
            format!("The social provider did not answer ({e})."),
        )
    })?;
    let status = res.status().as_u16();
    if status >= 400 {
        let code = code_for_status(status);
        let message = if code == UNVERIFIABLE_PROFILE {
            "The social provider could not find or read this profile.".to_owned()
        } else {
            format!("The social provider answered {status}.")
        };
        return Err(Trouble::new(code, message));
    }
    let body: Value = res.json().await.map_err(|_| {
        Trouble::new(
            TEMPORARY_ERROR,
            "The social provider answered something unreadable.",
        )
    })?;
    Ok(Profile {
        name: body
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        followers: body.get("followers").and_then(Value::as_i64),
        last_post_at: body
            .get("lastPostAt")
            .and_then(Value::as_str)
            .map(str::to_owned),
        url: body
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or(link)
            .to_owned(),
    })
}

/// Whole days from an RFC 3339 time to `now_ms`.
pub fn days_since(iso: &str, now_ms: i64) -> Option<i64> {
    let at = mongodb::bson::DateTime::parse_rfc3339_str(iso)
        .ok()?
        .timestamp_millis();
    Some(((now_ms - at).max(0)) / 86_400_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_on_most_words() {
        assert!(names_match(
            "Blue Tokai Coffee",
            "Blue Tokai Coffee Roasters - Indiranagar"
        ));
        assert!(names_match("Blue Tokai Coffee", "Blue Tokai"));
        assert!(!names_match("Blue Tokai Coffee", "Third Wave Coffee"));
        assert!(names_match("AB", "ab"));
    }

    #[test]
    fn titles_come_from_open_graph_first() {
        let html = r#"<html><head><title>Plain</title><meta property="og:title" content="Blue Cafe | Home"></head>"#;
        assert_eq!(page_title(html).as_deref(), Some("Blue Cafe | Home"));
        assert_eq!(
            page_title("<title>\n  Just  this </title>").as_deref(),
            Some("Just this")
        );
        assert_eq!(page_title("<p>no title</p>"), None);
    }

    #[test]
    fn statuses_become_codes() {
        assert_eq!(code_for_status(401), TOKEN_EXPIRED);
        assert_eq!(code_for_status(403), PERMISSION_MISSING);
        assert_eq!(code_for_status(429), RATE_LIMITED);
        assert_eq!(code_for_status(404), UNVERIFIABLE_PROFILE);
        assert_eq!(code_for_status(503), TEMPORARY_ERROR);
        assert!(is_api_trouble(RATE_LIMITED));
        assert!(!is_api_trouble(INSUFFICIENT_EVIDENCE));
    }

    #[test]
    fn a_listing_is_picked_by_name() {
        let body = [
            json!({ "title": "Other Place", "address": "x" }),
            json!({ "title": "Blue Cafe Koramangala", "address": "80 Ft Rd", "rating": 4.5, "ratingCount": 312,
                "url": "https://maps.google.com/?cid=42" }),
        ];
        let l = pick_listing("Blue Cafe", &body).unwrap();
        assert_eq!(l.reviews, Some(312));
        assert_eq!(l.url, "https://maps.google.com/?cid=42");
        assert!(pick_listing("Green Bistro", &body).is_none());
    }

    #[test]
    fn a_profile_is_read_from_the_search_result() {
        let pages = [
            json!({ "title": "Blue Cafe fans", "link": "https://www.instagram.com/bluecafefans/", "snippet": "9M followers" }),
            json!({ "title": "Blue Cafe (@bluecafe) • Instagram photos", "link": "https://www.instagram.com/bluecafe/?hl=en",
                "snippet": "12.5K Followers, 80 Following, 210 Posts" }),
        ];
        let p = pick_profile("instagram.com/BlueCafe", &pages).unwrap();
        assert_eq!((p.name.as_str(), p.followers), ("Blue Cafe", Some(12_500)));
        assert!(pick_profile("https://instagram.com/blue", &pages).is_none());
        for (text, n) in [
            ("1,234 followers", Some(1234)),
            ("2M+ subscribers", Some(2_000_000)),
            ("1.2b Followers", Some(1_200_000_000)),
            ("Following 12", None),
        ] {
            assert_eq!(followers_in(text), n, "{text}");
        }
    }

    #[test]
    fn days_are_whole() {
        let now = mongodb::bson::DateTime::parse_rfc3339_str("2026-01-11T00:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(days_since("2026-01-01T12:00:00Z", now), Some(9));
        assert_eq!(days_since("nope", now), None);
    }
}
