//! A site in several languages and countries. Its settings name the language it is written in and its markets: a
//! language like `hi`, or one with a country like `de-at`. Every address of the site is also at `/{market}/…`: the
//! same page with its texts put in the market's language (`kept`), its links kept in that market, a chooser at its
//! end, and the alternate tags search engines want. A text without a translation is shown as it was written.

pub mod kept;
pub mod words;

use crate::routes::{live, manager, member};
use crate::rules::{self, Part, text};
use crate::serve::Served;
use crate::{captions, seo};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::jobs::Job;
use portal_engine::mail::escape;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use words::Piece;

const CSS: &str = include_str!("languages.css");
const JS: &str = include_str!("languages.js");
/// A site is shown in at most so many markets.
const MARKETS_MAX: usize = 20;
/// How each language calls itself; any other shows by its code.
const OWN_NAMES: [(&str, &str); 28] = [
    ("en", "English"),
    ("hi", "हिन्दी"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("pt", "Português"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("ar", "العربية"),
    ("bn", "বাংলা"),
    ("ta", "தமிழ்"),
    ("te", "తెలుగు"),
    ("mr", "मराठी"),
    ("gu", "ગુજરાતી"),
    ("kn", "ಕನ್ನಡ"),
    ("ml", "മലയാളം"),
    ("pa", "ਪੰਜਾਬੀ"),
    ("ur", "اردو"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh", "中文"),
    ("ru", "Русский"),
    ("tr", "Türkçe"),
    ("id", "Bahasa Indonesia"),
    ("pl", "Polski"),
    ("uk", "Українська"),
    ("he", "עברית"),
    ("fa", "فارسی"),
];
/// Written from right to left.
const RIGHT_TO_LEFT: [&str; 4] = ["ar", "ur", "he", "fa"];

/// The language of a market: `de` of `de-at`.
pub fn language_of(market: &str) -> &str {
    market.split('-').next().unwrap_or(market)
}

pub fn direction(language: &str) -> &'static str {
    if RIGHT_TO_LEFT.contains(&language_of(language)) {
        "rtl"
    } else {
        "ltr"
    }
}

/// `de-AT`, as documents and search engines write it.
fn tag(market: &str) -> String {
    match market.split_once('-') {
        Some((language, country)) => format!("{language}-{}", country.to_uppercase()),
        None => market.to_owned(),
    }
}

fn own_name(market: &str) -> String {
    let language = language_of(market);
    let name = OWN_NAMES
        .iter()
        .find(|(code, _)| *code == language)
        .map_or_else(|| language.to_uppercase(), |(_, name)| (*name).to_owned());
    match market.split_once('-') {
        Some((_, country)) => format!("{name} ({})", country.to_uppercase()),
        None => name,
    }
}

/// What a site's settings say about its languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Languages {
    /// The language the site is written in.
    pub main: String,
    pub markets: Vec<String>,
}

fn listed(values: &Map<String, Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in values
        .get("markets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let m = m.trim().to_lowercase().replace('_', "-");
        if !m.is_empty() && !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

impl Languages {
    pub fn of(values: &Map<String, Value>) -> Self {
        Self {
            main: text(values, "language").unwrap_or_else(|| "en".into()),
            markets: listed(values),
        }
    }

    /// The languages something has to be translated into.
    pub fn others(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in &self.markets {
            let language = language_of(m);
            if language != self.main && !out.iter().any(|l| l == language) {
                out.push(language.to_owned());
            }
        }
        out
    }

    /// The market an address is in, and the address without it.
    pub fn split<'a>(&self, path: &'a str) -> (Option<&str>, &'a str) {
        let bare = path.strip_prefix('/').unwrap_or(path);
        let (first, _) = bare.split_once('/').unwrap_or((bare, ""));
        match self.markets.iter().find(|m| *m == first) {
            Some(m) => {
                let rest = &bare[first.len()..];
                (Some(m), if rest.is_empty() { "/" } else { rest })
            }
            None => (None, path),
        }
    }

    /// Every version of an address: its language tag and path, the main one first.
    pub fn versions(&self, path: &str) -> Vec<(String, String)> {
        let main = [(tag(&self.main), path.to_owned())];
        let markets = self.markets.iter().map(|m| {
            let end = if path == "/" { "" } else { path };
            (tag(m), format!("/{m}{end}"))
        });
        main.into_iter().chain(markets).collect()
    }
}

/// Puts the markets of a site in order, or says what is wrong with them.
pub fn check(values: &mut Map<String, Value>) -> Vec<(String, String)> {
    let mut wrong = Vec::new();
    let small = |s: &str| (2..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase());
    let l = Languages::of(values);
    if !small(&l.main) {
        let help = "Use the short code of a language, like en or hi.".to_owned();
        wrong.push(("language".into(), help));
    }
    let fits = |m: &String| match m.split_once('-') {
        Some((language, country)) => small(language) && country.len() == 2 && small(country),
        None => small(m),
    };
    if let Some(bad) = l.markets.iter().find(|m| !fits(m)) {
        let help = format!("“{bad}” is not a language like hi, or one with a country like de-at.");
        wrong.push(("markets".into(), help));
    } else if l.markets.contains(&l.main) {
        let help = "The language the site is written in needs no address of its own.";
        wrong.push(("markets".into(), help.into()));
    } else if l.markets.len() > MARKETS_MAX {
        let help = format!("Use at most {MARKETS_MAX} languages and countries.");
        wrong.push(("markets".into(), help));
    }
    values.insert("markets".into(), json!(l.markets));
    wrong
}

/// Is `path` below the address of one of the markets?
pub fn taken_by(l: &Languages, path: &str) -> Option<String> {
    let message = |m| format!("/{m} is where the site is in that language. Use another path.");
    l.split(path).0.map(message)
}

/// The chooser at the end of a page: every version of it, by the name its readers know it by.
fn chooser(l: &Languages, market: Option<&str>, path: &str) -> String {
    let at = market.unwrap_or("main");
    let mut out = format!(
        "<nav class=\"cms-languages\" data-cms-languages=\"{at}\" aria-label=\"Language\" translate=\"no\">"
    );
    let codes = std::iter::once("main").chain(l.markets.iter().map(String::as_str));
    for (code, (tag, to)) in codes.zip(l.versions(path)) {
        let name = own_name(if code == "main" { &l.main } else { code });
        let current = if code == at {
            " aria-current=\"true\""
        } else {
            ""
        };
        let _ = write!(
            out,
            "<a href=\"{}\" hreflang=\"{tag}\" lang=\"{tag}\" data-market=\"{code}\"{current}>{}</a>",
            escape(&to),
            escape(&name)
        );
    }
    out.push_str("</nav>");
    out
}

/// The texts of a drawn page: those in its HTML, its title and what search engines and shared links show.
const SAID: [&str; 5] = [
    "title",
    "description",
    "ogTitle",
    "ogDescription",
    "keywords",
];

pub fn texts_of(s: &Served) -> Vec<String> {
    let mut out = Vec::new();
    words::each(&s.part.html, |p| {
        if let Piece::Text(t) = p {
            out.push(t.to_owned());
        }
        None
    });
    let seo = SAID.iter().filter_map(|k| s.seo[*k].as_str());
    out.extend(
        std::iter::once(s.title.as_str())
            .chain(seo)
            .map(words::tidy)
            .filter(|t| words::has_words(t)),
    );
    out
}

/// Makes a drawn page the one of `market`: its words, links and what search engines are told, with the chooser.
pub async fn dress(
    records: &Records,
    org: &str,
    site: &RecordView,
    l: &Languages,
    (market, path): (Option<&str>, &str),
    s: &mut Served,
) -> ApiResult<()> {
    s.language = tag(market.unwrap_or(&l.main));
    if l.markets.is_empty() {
        return Ok(());
    }
    if let Some(market) = market {
        let language = language_of(market);
        let known = if language == l.main {
            std::collections::HashMap::new()
        } else {
            kept::known(records, org, &site.id, language, &texts_of(s)).await?
        };
        s.part.html = words::each(&s.part.html, |p| match p {
            Piece::Text(t) => known.get(t).cloned(),
            Piece::Link(to) => words::link(to, market, &l.markets),
        });
        let of = |t: &str| known.get(&words::tidy(t)).cloned();
        if let Some(new) = of(&s.title) {
            s.title = new;
        }
        for key in SAID {
            if let Some(new) = s.seo[key].as_str().and_then(of) {
                s.seo[key] = json!(new);
            }
        }
    }
    if s.status == 200 {
        let Part { html, css, js } = &mut s.part;
        html.push_str(&chooser(l, market, path));
        *css = format!("{CSS}\n{css}");
        *js = format!("{JS}\n{js}");
        if let Some(origin) = seo::origin(site) {
            let versions = l.versions(path).into_iter();
            s.alternates = versions
                .map(|(tag, to)| (tag, format!("{origin}{to}")))
                .collect();
            s.alternates
                .push(("x-default".into(), format!("{origin}{path}")));
        }
    }
    Ok(())
}

// What the Languages tab of a site does.

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/sites/{id}/languages", get(overview_route))
        .route("/o/{org}/sites/{id}/languages/look", post(look_route))
        .route(
            "/o/{org}/sites/{id}/languages/translate",
            post(translate_route),
        )
        .route("/o/{org}/sites/{id}/languages/{language}", get(texts_route))
        .route(
            "/o/{org}/sites/{id}/languages/{language}/{text}",
            put(save_route),
        )
}

async fn site_of(records: &Records, org: &str, id: &str) -> ApiResult<(RecordView, Languages)> {
    let site = live(records, org, "sites", id, "Site not found").await?;
    let l = Languages::of(&site.values);
    Ok((site, l))
}

/// The languages of a site and how much of it is translated.
pub async fn overview(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let (site, l) = site_of(records, org, id).await?;
    let (total, looked) = kept::found(records, org, id).await?;
    let mut items = Vec::new();
    for language in l.others() {
        let (done, by_people) = kept::done(records, org, id, &language).await?;
        items.push(json!({
            "language": language, "name": captions::label(&language), "translated": done, "byPeople": by_people,
            "missing": total.saturating_sub(done),
        }));
    }
    let origin = seo::origin(&site);
    let markets: Vec<Value> = l
        .markets
        .iter()
        .map(|m| {
            let url = origin.as_ref().map(|o| format!("{o}/{m}"));
            json!({ "market": m, "name": own_name(m), "path": format!("/{m}"), "url": url })
        })
        .collect();
    Ok(json!({
        "main": { "language": l.main, "name": captions::label(&l.main) },
        "markets": markets, "languages": items, "texts": total, "lookedAt": looked,
        "auto": rules::flag(&site.values, "autoTranslate"),
    }))
}

async fn overview_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(overview(&state.records, &org, &id).await?))
}

/// Reads the pages of the site and keeps which texts there are to translate.
pub async fn look(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let (site, _) = site_of(records, org, id).await?;
    kept::look(records, org, &site).await?;
    overview(records, org, id).await
}

async fn look_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(look(&state.records, &org, &id).await?))
}

fn translated_into(l: &Languages, language: &str) -> ApiResult<()> {
    if l.others().iter().any(|o| o == language) {
        return Ok(());
    }
    Err(ApiError::not_found(
        "The site is not shown in this language.",
    ))
}

/// Starts the AI on what has no translation yet, in one language or all of them.
pub async fn translate(
    records: &Records,
    org: &str,
    id: &str,
    language: Option<&str>,
    by: &str,
) -> ApiResult<Job> {
    let (site, l) = site_of(records, org, id).await?;
    if let Some(one) = language {
        translated_into(&l, one)?;
    }
    if l.others().is_empty() {
        return Err(ApiError::bad_request(
            "Add another language in the site's settings first.",
        ));
    }
    kept::start(records, org, &site, language, by).await
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Order {
    language: Option<String>,
}

/// It costs the organization's AI credit, so an owner or admin starts it.
async fn translate_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(order): Json<Order>,
) -> ApiResult<Response> {
    let user = manager(&state, &headers, &org).await?;
    let language = order.language.as_deref().filter(|l| !l.is_empty());
    let made = translate(&state.records, &org, &id, language, &user.email).await?;
    let made = made.for_viewer(&user.email, true);
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Wanted {
    /// `missing`, `translated`, or empty for all.
    pub state: String,
    /// Words in the text or its translation.
    pub q: String,
    /// From 1, 25 texts each.
    pub page: u64,
}

pub async fn texts(
    records: &Records,
    org: &str,
    id: &str,
    language: &str,
    wanted: &Wanted,
) -> ApiResult<Value> {
    let (_, l) = site_of(records, org, id).await?;
    translated_into(&l, language)?;
    kept::list(records, org, id, language, wanted).await
}

async fn texts_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, language)): Path<(String, String, String)>,
    Query(wanted): Query<Wanted>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let found = texts(&state.records, &org, &id, &language, &wanted).await?;
    Ok(Json(found))
}

#[derive(Debug, Deserialize)]
struct Written {
    translation: String,
}

/// Keeps what a person wrote for one text; nothing takes the translation away.
pub async fn save(
    records: &Records,
    org: &str,
    (id, language, text): (&str, &str, &str),
    translation: &str,
    by: &str,
) -> ApiResult<Value> {
    let (_, l) = site_of(records, org, id).await?;
    translated_into(&l, language)?;
    kept::write(records, org, (id, language, text), translation, by).await
}

async fn save_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, language, text)): Path<(String, String, String, String)>,
    Json(b): Json<Written>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let which = (id.as_str(), language.as_str(), text.as_str());
    let saved = save(&state.records, &org, which, &b.translation, &user.email).await?;
    Ok(Json(saved))
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SiteArgs {
    /// The site's id.
    site: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct TranslateArgs {
    /// The site's id.
    site: String,
    /// The language's code, like `de`; left out, every language of the site.
    language: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct TextsArgs {
    /// The site's id.
    site: String,
    /// The language's code, like `de`.
    language: String,
    #[serde(flatten)]
    wanted: Wanted,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SaveArgs {
    /// The site's id.
    site: String,
    /// The language's code, like `de`.
    language: String,
    /// The text's id, from `list_site_texts`.
    text: String,
    /// How it reads in that language. Empty: visitors see the text as it was written again.
    translation: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_site_languages",
            "The languages and countries a site is shown in, their addresses, and how many of its texts are translated in each. The languages themselves are the site's `markets` and `language` fields (update_record).",
            |call: ToolCall, a: SiteArgs| async move {
                overview(&call.state.records, &call.org, &a.site).await
            },
        )
        .for_members(),
        McpTool::read(
            "list_site_texts",
            "The texts of a site with their translation in one language, 25 at a time; `state` missing shows those without one.",
            |call: ToolCall, a: TextsArgs| async move {
                texts(&call.state.records, &call.org, &a.site, &a.language, &a.wanted).await
            },
        )
        .for_members(),
        McpTool::write(
            "look_for_site_texts",
            "Reads the live pages of a site again and keeps which texts there are to translate.",
            |call: ToolCall, a: SiteArgs| async move {
                look(&call.state.records, &call.org, &a.site).await
            },
        )
        .for_members(),
        McpTool::write(
            "translate_site",
            "Lets the organization's AI translate the texts of a site that have no translation yet, as a background job (it costs AI credit). Visitors see the results at once; what a person wrote stays.",
            |call: ToolCall, a: TranslateArgs| async move {
                let by = &call.actor.email;
                translate(&call.state.records, &call.org, &a.site, a.language.as_deref(), by).await
            },
        )
        .confirmed(),
        McpTool::write(
            "save_site_text",
            "Writes how one text of a site reads in a language. Visitors see it at once.",
            |call: ToolCall, a: SaveArgs| async move {
                let which = (a.site.as_str(), a.language.as_str(), a.text.as_str());
                let by = &call.actor.email;
                save(&call.state.records, &call.org, which, &a.translation, by).await
            },
        )
        .for_members(),
    ]
}

#[cfg(test)]
mod unit {
    use super::*;

    fn site(values: &Value) -> Languages {
        Languages::of(values.as_object().unwrap())
    }

    #[test]
    fn markets_are_put_in_order_and_checked() {
        let mut v = json!({ "markets": [" DE_AT", "hi", "hi", "", 5, "en-in"] });
        let v = v.as_object_mut().unwrap();
        assert!(check(v).is_empty());
        assert_eq!(v["markets"], json!(["de-at", "hi", "en-in"]));
        let l = Languages::of(v);
        assert_eq!(l.others(), ["de", "hi"]);
        let many: Vec<String> = ('a'..='u').map(|c| format!("x{c}")).collect();
        for (bad, field) in [
            (json!({ "language": "english" }), "language"),
            (json!({ "markets": ["german"] }), "markets"),
            (json!({ "markets": ["de-austria"] }), "markets"),
            (json!({ "language": "hi", "markets": ["hi"] }), "markets"),
            (json!({ "markets": many }), "markets"),
        ] {
            let mut bad = bad.as_object().unwrap().clone();
            assert_eq!(check(&mut bad)[0].0, field, "{bad:?}");
        }
    }

    #[test]
    fn an_address_is_in_one_market() {
        let l = site(&json!({ "markets": ["de-at", "ar"] }));
        for (path, market, rest) in [
            ("/", None, "/"),
            ("/de-at", Some("de-at"), "/"),
            ("/ar/about/us", Some("ar"), "/about/us"),
            ("/arena", None, "/arena"),
        ] {
            assert_eq!(l.split(path), (market, rest), "{path}");
        }
        assert!(taken_by(&l, "/ar/x").is_some() && taken_by(&l, "/x/ar").is_none());
        let at: Vec<_> = l.versions("/").into_iter().map(|(_, p)| p).collect();
        assert_eq!(at, ["/", "/de-at", "/ar"]);
        let html = chooser(&l, Some("ar"), "/about");
        assert!(html.contains("<a href=\"/de-at/about\" hreflang=\"de-AT\" lang=\"de-AT\" data-market=\"de-at\">Deutsch (AT)</a>"), "{html}");
        assert!(html.contains("data-market=\"ar\" aria-current=\"true\">العربية</a>"));
        assert_eq!(
            (own_name("xh"), direction("ar"), direction("de-at")),
            ("XH".into(), "rtl", "ltr")
        );
    }
}
