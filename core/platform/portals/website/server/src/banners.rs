//! Top strips and page banners. They are records of the `offers` module (its field `placement` says `strip` or
//! `page`; an offer for an Offers block has neither), so they are written, searched and exported like the rest. Here
//! are the rules of a banner, how it is drawn into the pages a visitor gets, the counts the visitor's browser sends
//! (only when the visitor allowed analytics), and the routes and MCP tools that switch, order and delete banners.

use crate::guards;
use crate::live::{self, href, source};
use crate::public::{limit, open_org};
use crate::routes::{self, internal, member, view};
use crate::rules::{self, Errors, text};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;
use std::time::Duration;

/// The styles of strips and page banners, and what counts them and lets a visitor close one.
pub const CSS: &str = include_str!("banners.css");
pub const JS: &str = include_str!("banners.js");

const DAYS: &str = "_banner_days";
const DAY_MS: i64 = 24 * 3_600_000;
/// How long the counts of a day are kept, and the most a table can look back.
pub const KEEP_DAYS: i64 = 400;
const SHOWN_DAYS: i64 = 30;
/// Counts per client address and per organization, per minute: one visit sends a handful.
const COUNT_LIMIT: Limit = Limit::per_minute(120, 20_000);

pub const PRIORITY_MAX: f64 = 9999.0;
const NAME_MAX: usize = 80;
const TEXT_MAX: usize = 160;
const HEADING_MAX: usize = 120;
const BODY_MAX: usize = 400;
const LABEL_MAX: usize = 40;
const ALT_MAX: usize = 160;
const URL_MAX: usize = 1000;
const NO_BANNER: &str = "Banner not found";

/// What a browser may tell about a banner, and the counter each is kept in.
const EVENTS: [(&str, &str); 5] = [
    ("impression", "i"),
    ("click", "c"),
    ("link", "l"),
    ("terms", "t"),
    ("close", "x"),
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/banners", get(list))
        .route("/o/{org}/banners/{id}/enabled", post(set_enabled))
        .route("/o/{org}/banners/{id}/priority", post(set_priority))
}

pub fn public_routes() -> Router<AppState> {
    Router::new().route("/public/o/{org}/banners/{id}/count", post(count))
}

/// Counts of a day go by themselves once their `expireAt` has passed.
pub async fn expire_by_date(days: &Collection<Document>) -> Result<(), mongodb::error::Error> {
    let gone = IndexOptions::builder().expire_after(Duration::from_secs(0));
    days.create_index(
        IndexModel::builder()
            .keys(doc! { "expireAt": 1 })
            .options(gone.build())
            .build(),
    )
    .await?;
    Ok(())
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let days = db.collection::<Document>(DAYS);
    crate::banners::expire_by_date(&days).await?;
    days.create_index(
        IndexModel::builder()
            .keys(doc! { "org": 1, "day": 1 })
            .build(),
    )
    .await?;
    Ok(())
}

// ---- What a banner is ----

/// `strip`, `page`, or `offer` for a record that is an offer for an Offers block.
pub fn kind_of(values: &Map<String, Value>) -> &str {
    match text(values, "placement").as_deref() {
        Some("strip") => "strip",
        Some("page") => "page",
        _ => "offer",
    }
}

pub fn is_banner(r: &RecordView) -> bool {
    kind_of(&r.values) != "offer"
}

fn tags(values: &Map<String, Value>, key: &str) -> Vec<String> {
    values
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a banner shows on `site`: the site it names or one of the others it lists; every site when it names none.
fn serves(values: &Map<String, Value>, site: &RecordView) -> bool {
    let own = text(values, "site");
    let also = tags(values, "alsoOn");
    if own.is_none() && also.is_empty() {
        return true;
    }
    let key = text(&site.values, "key").unwrap_or_default();
    own.is_some_and(|s| s == site.id) || also.contains(&key)
}

/// Whether the address `path` is one of the banner's pages: none listed means every page, `/blog/*` the pages under
/// /blog, anything else that page alone.
pub fn on_page(patterns: &[String], path: &str) -> bool {
    let plain = |s: &str| {
        let t = s.trim().to_lowercase();
        if t.len() > 1 {
            t.trim_end_matches('/').to_owned()
        } else {
            t
        }
    };
    let path = plain(path);
    patterns.is_empty()
        || patterns.iter().any(|p| match p.strip_suffix('*') {
            Some(prefix) => path.starts_with(&prefix.to_lowercase()),
            None => plain(p) == path,
        })
}

/// The banners that run now on `site`, strips first, the higher priority first.
pub async fn running(
    records: &Records,
    org: &str,
    site: &RecordView,
) -> ApiResult<Vec<RecordView>> {
    let now = rules::now_millis();
    let mut on = Map::new();
    on.insert("active".into(), json!(true));
    let mut list: Vec<RecordView> = records
        .all(org, "offers", &on)
        .await?
        .into_iter()
        .filter(is_banner)
        .filter(|r| serves(&r.values, site))
        .filter(|r| live::runs_at(r, now))
        .collect();
    list.sort_by(order);
    Ok(list)
}

fn priority(r: &RecordView) -> f64 {
    rules::number(&r.values, "priority").unwrap_or(0.0)
}

/// Higher priority first; the older banner first among equals.
fn order(a: &RecordView, b: &RecordView) -> std::cmp::Ordering {
    priority(b)
        .total_cmp(&priority(a))
        .then_with(|| a.created_at.cmp(&b.created_at))
}

// ---- Drawing ----

/// What the banners add to one page.
#[derive(Debug, Default)]
pub struct Placed {
    pub strips: String,
    top: String,
    middle: String,
    bottom: String,
}

impl Placed {
    pub fn is_empty(&self) -> bool {
        self.strips.is_empty()
            && self.top.is_empty()
            && self.middle.is_empty()
            && self.bottom.is_empty()
    }

    /// The page's own body with its banners at the top, in the middle (between two of its sections) and at the
    /// bottom.
    pub fn around(&self, html: &str) -> String {
        let cut = middle_at(html);
        format!(
            "{}{}{}{}{}",
            self.top,
            &html[..cut],
            self.middle,
            &html[cut..],
            self.bottom
        )
    }
}

static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?s)<!--.*?-->|<(/?)([a-zA-Z][a-zA-Z0-9-]*)[^>]*?(/?)>").expect("tag")
});
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr", "param",
];

/// Where the middle of a page is: after the section that is in the middle of its top-level elements, or at the end
/// when the page has one or none.
fn middle_at(html: &str) -> usize {
    let mut depth = 0_i32;
    let mut cuts = Vec::new();
    for c in TAG.captures_iter(html) {
        let whole = c.get(0).expect("match");
        let (Some(slash), Some(name), Some(end)) = (c.get(1), c.get(2), c.get(3)) else {
            continue;
        };
        if !end.as_str().is_empty() || VOID.contains(&name.as_str().to_lowercase().as_str()) {
            continue;
        }
        if slash.as_str().is_empty() {
            depth += 1;
        } else {
            depth = (depth - 1).max(0);
            if depth == 0 {
                cuts.push(whole.end());
            }
        }
    }
    if cuts.len() < 2 {
        return html.len();
    }
    cuts[(cuts.len() - 1) / 2]
}

/// What a banner's link goes to: the banner's tracking id goes along, so the site can tell where a visit came from.
fn tracked(url: &str, id: &str) -> String {
    let url = url.trim();
    if !(url.starts_with('/') || url.starts_with("http")) {
        return url.to_owned();
    }
    let (base, hash) = url.split_once('#').map_or((url, ""), |(b, h)| (b, h));
    let join = if base.contains('?') { '&' } else { '?' };
    let hash = if hash.is_empty() {
        String::new()
    } else {
        format!("#{hash}")
    };
    format!("{base}{join}banner={id}{hash}")
}

const ICONS: [(&str, &str); 9] = [
    ("gift", "\u{1F381}"),
    ("offer", "\u{1F3F7}\u{FE0F}"),
    ("megaphone", "\u{1F4E3}"),
    ("star", "\u{2B50}"),
    ("bolt", "\u{26A1}"),
    ("celebration", "\u{1F389}"),
    ("percent", "%"),
    ("rocket", "\u{1F680}"),
    ("info", "\u{2139}\u{FE0F}"),
];

fn word(v: &Map<String, Value>, key: &str) -> String {
    text(v, key).unwrap_or_default()
}

fn choice<'a>(v: &'a Map<String, Value>, key: &str, of: &[&'a str], normal: &'a str) -> &'a str {
    let given = text(v, key);
    of.iter()
        .copied()
        .find(|o| Some(*o) == given.as_deref())
        .unwrap_or(normal)
}

const THEMES: [&str; 8] = [
    "brand", "sunset", "royal", "ocean", "forest", "gold", "midnight", "site",
];
const ANIMATIONS: [&str; 5] = ["none", "marquee", "pulse", "shine", "bounce"];

fn close_button(r: &RecordView, class: &str) -> String {
    if r.values.get("dismissible").and_then(Value::as_bool) == Some(false) {
        return String::new();
    }
    format!(
        "<button type=\"button\" class=\"{class}\" data-cms-close aria-label=\"Close this message\">&times;</button>"
    )
}

/// A top strip.
fn strip(r: &RecordView, id: &str, api: &str) -> String {
    let v = &r.values;
    let theme = choice(v, "theme", &THEMES, "brand");
    let animation = choice(v, "animation", &ANIMATIONS, "none");
    let mut class = format!("cms-strip cms-theme-{theme} cms-anim-{animation}");
    if animation == "marquee" {
        let speed = choice(v, "marqueeSpeed", &["slow", "normal", "fast"], "normal");
        let direction = choice(v, "marqueeDirection", &["left", "right"], "left");
        let _ = write!(class, " cms-speed-{speed} cms-dir-{direction}");
    }
    let line = escape(&word(v, "text"));
    let link = text(v, "buttonUrl").map(|u| href(&tracked(&u, id)));
    let label = text(v, "buttonLabel");
    let (line, button) = match (&link, &label) {
        (Some(to), Some(label)) => (
            line,
            format!(
                "<a class=\"cms-strip-link\" data-cms-link href=\"{to}\">{}</a>",
                escape(label)
            ),
        ),
        // Without words of its own for the button, the whole text is the link.
        (Some(to), None) => (
            format!("<a data-cms-link href=\"{to}\">{line}</a>"),
            String::new(),
        ),
        _ => (line, String::new()),
    };
    let icon = ICONS
        .iter()
        .find(|(k, _)| Some(*k) == text(v, "icon").as_deref())
        .map(|(_, glyph)| {
            format!("<span class=\"cms-strip-icon\" aria-hidden=\"true\">{glyph}</span>")
        })
        .unwrap_or_default();
    let terms = match (text(v, "termsUrl"), text(v, "termsLabel")) {
        (Some(to), Some(label)) => format!(
            "<span class=\"cms-strip-terms\"><a data-cms-terms href=\"{}\">{}</a></span>",
            href(&to),
            escape(&label)
        ),
        _ => String::new(),
    };
    format!(
        "<div class=\"{class}\" data-cms-banner=\"{id}\" data-cms-api=\"{api}\" role=\"region\" aria-label=\"Announcement\"><div class=\"cms-strip-inner\">{icon}<span class=\"cms-strip-line\"><span class=\"cms-strip-track\">{line}</span></span>{button}{terms}</div>{}</div>",
        close_button(r, "cms-strip-close")
    )
}

/// A banner on the page: a heading, words and a button, or a picture.
fn banner(r: &RecordView, id: &str, api: &str) -> String {
    let v = &r.values;
    let close = close_button(r, "cms-banner-close");
    if choice(v, "style", &["plain", "image"], "plain") == "image" {
        let Some(desktop) = source(text(v, "imageUrl").as_deref()) else {
            return String::new();
        };
        let phone = source(text(v, "imageMobileUrl").as_deref())
            .map(|p| format!("<source media=\"(max-width:640px)\" srcset=\"{p}\">"))
            .unwrap_or_default();
        let picture = format!(
            "<picture>{phone}<img src=\"{desktop}\" alt=\"{}\" loading=\"lazy\"></picture>",
            escape(&word(v, "imageAlt"))
        );
        let inside = match text(v, "buttonUrl") {
            Some(to) => format!(
                "<a data-cms-link href=\"{}\">{picture}</a>",
                href(&tracked(&to, id))
            ),
            None => picture,
        };
        return format!(
            "<section class=\"cms-banner cms-banner-image\" data-cms-banner=\"{id}\" data-cms-api=\"{api}\">{inside}{close}</section>"
        );
    }
    let theme = choice(v, "theme", &THEMES, "brand");
    let mut inner = format!("<h2>{}</h2>", escape(&word(v, "heading")));
    if let Some(body) = text(v, "text") {
        let _ = write!(inner, "<p>{}</p>", escape(&body).replace('\n', "<br>"));
    }
    if let (Some(to), Some(label)) = (text(v, "buttonUrl"), text(v, "buttonLabel")) {
        let _ = write!(
            inner,
            "<a class=\"cms-banner-button\" data-cms-link href=\"{}\">{}</a>",
            href(&tracked(&to, id)),
            escape(&label)
        );
    }
    format!(
        "<section class=\"cms-banner cms-banner-plain cms-theme-{theme}\" data-cms-banner=\"{id}\" data-cms-api=\"{api}\"><div class=\"cms-banner-inner\">{inner}</div>{close}</section>"
    )
}

/// The banners of `site` for the page at `path`.
pub async fn placed(
    records: &Records,
    org: &str,
    site: &RecordView,
    path: &str,
) -> ApiResult<Placed> {
    let api = format!("{}/api/public/o/{org}", portal_url("website"));
    let mut out = Placed::default();
    for r in running(records, org, site).await? {
        let Some(id) = text(&r.values, "trackingId") else {
            continue;
        };
        if kind_of(&r.values) == "strip" {
            out.strips.push_str(&strip(&r, &id, &api));
            continue;
        }
        if !on_page(&tags(&r.values, "pages"), path) {
            continue;
        }
        let part = banner(&r, &id, &api);
        match choice(&r.values, "position", &["top", "middle", "bottom"], "top") {
            "middle" => out.middle.push_str(&part),
            "bottom" => out.bottom.push_str(&part),
            _ => out.top.push_str(&part),
        }
    }
    Ok(out)
}

// ---- Counts ----

/// What the browsers counted for one banner.
#[derive(Debug, Default, Clone, Copy)]
pub struct Figures {
    pub impressions: i64,
    pub clicks: i64,
    pub links: i64,
    pub terms: i64,
    pub closes: i64,
}

impl Figures {
    /// Clicks for every hundred impressions, to two places.
    pub fn ctr(&self) -> f64 {
        if self.impressions <= 0 {
            return 0.0;
        }
        (self.clicks as f64 / self.impressions as f64 * 10_000.0).round() / 100.0
    }

    pub fn json(&self) -> Value {
        json!({
            "impressions": self.impressions, "clicks": self.clicks, "linkClicks": self.links,
            "termsClicks": self.terms, "closes": self.closes, "ctr": self.ctr(),
        })
    }
}

fn day_of(millis: i64) -> String {
    rules::rfc3339(millis).chars().take(10).collect()
}

#[derive(Deserialize)]
struct Count {
    event: String,
    /// The visitor allowed analytics. Nothing is kept without it.
    #[serde(default)]
    analytics: bool,
}

/// `POST banners/{tracking id}/count`: a visitor's browser says what happened to a banner. Counted per day, never per
/// person; nothing is kept when the visitor did not allow analytics.
async fn count(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Count>,
) -> ApiResult<Json<Value>> {
    limit(&state, &headers, "website-banner-count", &org, COUNT_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let Some((_, field)) = EVENTS.iter().find(|(e, _)| *e == body.event) else {
        return Err(ApiError::invalid(
            [("event".to_owned(), "Unknown event.".to_owned())].into(),
        ));
    };
    if !body.analytics {
        return Ok(Json(json!({ "counted": false })));
    }
    let found = by_tracking_id(records, &org, &id).await?;
    if !found.is_some_and(|r| rules::flag(&r.values, "active")) {
        return Err(ApiError::not_found("No such banner."));
    }
    let now = rules::now_millis();
    let day = day_of(now);
    records
        .db
        .collection::<Document>(DAYS)
        .update_one(
            doc! { "_id": format!("{org}:{id}:{day}") },
            doc! {
                "$inc": { *field: 1_i64 },
                "$setOnInsert": { "org": &org, "banner": &id, "day": &day, "expireAt": DateTime::from_millis(now + KEEP_DAYS * DAY_MS) },
            },
        )
        .upsert(true)
        .await
        .map_err(|e| internal(&e))?;
    Ok(Json(json!({ "counted": true })))
}

async fn by_tracking_id(records: &Records, org: &str, id: &str) -> ApiResult<Option<RecordView>> {
    let mut of = Map::new();
    of.insert("trackingId".into(), json!(id));
    Ok(records
        .all(org, "offers", &of)
        .await?
        .into_iter()
        .find(is_banner))
}

/// What was counted in the last `days` days, by tracking id.
pub async fn figures(
    records: &Records,
    org: &str,
    days: i64,
) -> ApiResult<HashMap<String, Figures>> {
    let from = day_of(rules::now_millis() - (days - 1) * DAY_MS);
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(DAYS)
        .find(doc! { "org": org, "day": { "$gte": from } })
        .await
        .map_err(|e| internal(&e))?
        .try_collect()
        .await
        .map_err(|e| internal(&e))?;
    let mut out: HashMap<String, Figures> = HashMap::new();
    for d in docs {
        let Ok(banner) = d.get_str("banner") else {
            continue;
        };
        let n = |k: &str| {
            d.get_i64(k)
                .or_else(|_| d.get_i32(k).map(i64::from))
                .unwrap_or(0)
        };
        let f = out.entry(banner.to_owned()).or_default();
        f.impressions += n("i");
        f.clicks += n("c");
        f.links += n("l");
        f.terms += n("t");
        f.closes += n("x");
    }
    Ok(out)
}

fn days_of(asked: Option<i64>) -> ApiResult<i64> {
    let days = asked.unwrap_or(SHOWN_DAYS);
    if (7..=KEEP_DAYS).contains(&days) {
        return Ok(days);
    }
    let message = format!("Choose 7 to {KEEP_DAYS} days.");
    Err(ApiError::invalid([("days".to_owned(), message)].into()))
}

// ---- The table ----

/// Every banner with where it shows and what was counted in the last `days` days.
pub async fn table(records: &Records, org: &str, days: Option<i64>) -> ApiResult<Value> {
    let days = days_of(days)?;
    let counted = figures(records, org, days).await?;
    let sites = records.all(org, "sites", &Map::new()).await?;
    let name_of = |key: &str| {
        sites
            .iter()
            .find(|s| text(&s.values, "key").as_deref() == Some(key))
            .and_then(|s| text(&s.values, "name"))
            .unwrap_or_else(|| key.to_owned())
    };
    let mut list: Vec<RecordView> = records
        .all(org, "offers", &Map::new())
        .await?
        .into_iter()
        .filter(is_banner)
        .collect();
    list.sort_by(|a, b| {
        let kind = |r: &RecordView| u8::from(kind_of(&r.values) != "strip");
        kind(a).cmp(&kind(b)).then_with(|| order(a, b))
    });
    let rows: Vec<Value> = list
        .iter()
        .map(|r| {
            let own = text(&r.values, "site")
                .and_then(|id| sites.iter().find(|s| s.id == id))
                .and_then(|s| text(&s.values, "key"));
            let on: Vec<String> = own
                .into_iter()
                .chain(tags(&r.values, "alsoOn"))
                .map(|k| name_of(&k))
                .collect();
            let f = text(&r.values, "trackingId")
                .and_then(|id| counted.get(&id).copied())
                .unwrap_or_default();
            json!({ "banner": view(r), "kind": kind_of(&r.values), "sites": on, "figures": f.json() })
        })
        .collect();
    Ok(json!({ "days": days, "rows": rows }))
}

#[derive(Deserialize)]
struct DaysQuery {
    days: Option<i64>,
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<DaysQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(table(&state.records, &org, q.days).await?))
}

#[derive(Deserialize)]
struct EnabledBody {
    enabled: bool,
}

async fn set_enabled(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<EnabledBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let on = enable(&state.records, &org, &id, body.enabled, &user.email).await?;
    Ok(Json(view(&on)))
}

#[derive(Deserialize)]
struct PriorityBody {
    priority: i64,
}

async fn set_priority(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<PriorityBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let moved = reorder(&state.records, &org, &id, body.priority, &user.email).await?;
    Ok(Json(view(&moved)))
}

// ---- Writing ----

fn invalid(field: &str, message: &str) -> ApiError {
    ApiError::invalid([(field.to_owned(), message.to_owned())].into())
}

/// A banner by its record id.
pub async fn find(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    let r = routes::live(records, org, "offers", id, NO_BANNER).await?;
    if is_banner(&r) {
        Ok(r)
    } else {
        Err(ApiError::not_found(NO_BANNER))
    }
}

/// Saves a banner: a new one without `id`, otherwise the fields given over the ones it has. The same rules as every
/// other way of writing one.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    given: &Map<String, Value>,
    by: &str,
) -> ApiResult<RecordView> {
    let actor = Actor::person(by);
    for _ in 0..2 {
        let current = match id {
            Some(id) => Some(find(records, org, id).await?),
            None => None,
        };
        let mut values = current
            .as_ref()
            .map(|c| c.values.clone())
            .unwrap_or_default();
        values.extend(given.clone());
        if current.is_none() && !is_banner_values(&values) {
            return Err(invalid("placement", "Choose a top strip or a page banner."));
        }
        let mut draft = Draft {
            org: org.to_owned(),
            module: "offers".to_owned(),
            via: Via::Api,
            kind: if current.is_some() {
                WriteKind::Update
            } else {
                WriteKind::Create
            },
            actor: by.to_owned(),
            current: current.clone(),
            values,
        };
        guards::check(records, &mut draft).await?;
        match &current {
            None => {
                return records
                    .create(org, "offers", &draft.values, None, &actor)
                    .await;
            }
            Some(c) => match records
                .update(org, "offers", &c.id, &draft.values, c.version, &actor)
                .await?
            {
                Outcome::Done(v) => return Ok(v),
                Outcome::NotFound => return Err(ApiError::not_found(NO_BANNER)),
                Outcome::Conflict(_) => {}
            },
        }
    }
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "This banner was changed a moment ago. Try again.",
    ))
}

fn is_banner_values(values: &Map<String, Value>) -> bool {
    kind_of(values) != "offer"
}

/// Switches a banner on or off. On, it shows on its sites at once.
pub async fn enable(
    records: &Records,
    org: &str,
    id: &str,
    on: bool,
    by: &str,
) -> ApiResult<RecordView> {
    let mut set = Map::new();
    set.insert("active".into(), json!(on));
    save(records, org, Some(id), &set, by).await
}

/// Puts a banner at a priority, 0 to 9999: the higher one shows first.
pub async fn reorder(
    records: &Records,
    org: &str,
    id: &str,
    priority: i64,
    by: &str,
) -> ApiResult<RecordView> {
    if !(0..=9999).contains(&priority) {
        return Err(invalid("priority", "Choose 0 to 9999."));
    }
    let mut set = Map::new();
    set.insert("priority".into(), json!(priority));
    save(records, org, Some(id), &set, by).await
}

pub async fn delete(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<()> {
    find(records, org, id).await?;
    match records
        .set_deleted(org, "offers", id, true, None, &Actor::person(by))
        .await?
    {
        Outcome::Done(_) => Ok(()),
        Outcome::Conflict(_) | Outcome::NotFound => Err(ApiError::not_found(NO_BANNER)),
    }
}

// ---- Rules ----

fn too_long(e: &mut Errors, d: &Draft, key: &str, most: usize, what: &str) {
    if d.text(key).trim().chars().count() > most {
        e.insert(
            key.into(),
            format!("{what} can be {most} characters at most."),
        );
    }
}

/// A link a banner may have: a page of the site or a web address.
fn link(e: &mut Errors, d: &Draft, key: &str) {
    let to = d.text(key).trim();
    if to.is_empty() {
        return;
    }
    if to.chars().count() > URL_MAX {
        e.insert(
            key.into(),
            format!("A link can be {URL_MAX} characters at most."),
        );
    } else if !rules::is_nav_url(to) {
        let help = "Use a page of the site like /pricing, or a full web address.";
        e.insert(key.into(), help.into());
    }
}

/// A picture a page may load: an https link or a path of the site.
fn picture(e: &mut Errors, d: &Draft, key: &str) {
    let to = d.text(key).trim();
    if !to.is_empty()
        && (to.chars().count() > URL_MAX
            || !(rules::is_https_or_site_path(to) || rules::is_own_file(to)))
    {
        e.insert(
            key.into(),
            "Use an https link or a path of the site.".into(),
        );
    }
}

/// A pattern of pages: `/`, `/pricing` or `/blog/*`.
fn page_pattern(p: &str) -> bool {
    let body = p.strip_suffix('*').map_or(p, |b| b);
    p.starts_with('/')
        && !p.contains(char::is_whitespace)
        && !body.contains('*')
        && (p.len() == body.len() || body.ends_with('/'))
}

/// An unused tracking id: TS for a top strip, PB for a page banner.
async fn new_tracking_id(records: &Records, org: &str, kind: &str) -> ApiResult<String> {
    let prefix = if kind == "strip" { "TS" } else { "PB" };
    for _ in 0..8 {
        let code: String = portal_engine::seal::token(12)
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(6)
            .collect::<String>()
            .to_uppercase();
        let id = format!("{prefix}-{code}");
        if code.len() == 6 && by_tracking_id(records, org, &id).await?.is_none() {
            return Ok(id);
        }
    }
    Err(ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "Could not make a tracking id. Try again.",
    ))
}

/// The rules of a banner (`placement` strip or page), on every write.
pub async fn check(records: &Records, d: &mut Draft) -> ApiResult<()> {
    let kind = kind_of(&d.values).to_owned();
    let was = if d.was("placement").is_empty() {
        "offer"
    } else {
        d.was("placement")
    };
    if d.current.is_some() && was != kind {
        return Err(invalid(
            "placement",
            "The kind of a banner cannot change. Make a new one.",
        ));
    }
    let mut e = Errors::new();
    too_long(&mut e, d, "title", NAME_MAX, "The name");
    if d.text("title").trim().is_empty() {
        e.insert("title".into(), "Give the banner a name.".into());
    }
    if let Some(n) = rules::number(&d.values, "priority")
        && (n.fract() != 0.0 || !(0.0..=PRIORITY_MAX).contains(&n))
    {
        e.insert(
            "priority".into(),
            "Choose a whole number from 0 to 9999.".into(),
        );
    }
    let mut also = Vec::new();
    let sites = records.all(&d.org, "sites", &Map::new()).await?;
    for key in tags(&d.values, "alsoOn") {
        let key = key.to_lowercase();
        if !sites
            .iter()
            .any(|s| text(&s.values, "key").as_deref() == Some(key.as_str()))
        {
            e.insert("alsoOn".into(), format!("No site has the key “{key}”."));
        } else if !also.contains(&key) {
            also.push(key);
        }
    }
    d.values.insert("alsoOn".into(), json!(also));
    link(&mut e, d, "buttonUrl");
    too_long(&mut e, d, "buttonLabel", LABEL_MAX, "The button words");
    let at = |key: &str| rules::instant(d.text(key));
    if let (Some(from), Some(to)) = (at("startsAt"), at("endsAt"))
        && to <= from
    {
        e.insert("endsAt".into(), "Choose an end after the start.".into());
    }
    if kind == "strip" {
        if d.text("text").trim().is_empty() {
            e.insert("text".into(), "Write the line visitors will read.".into());
        }
        too_long(&mut e, d, "text", TEXT_MAX, "The line");
        link(&mut e, d, "termsUrl");
        too_long(&mut e, d, "termsLabel", LABEL_MAX, "The terms words");
        let (url, label) = (d.text("termsUrl").trim(), d.text("termsLabel").trim());
        if !url.is_empty() && label.is_empty() {
            e.insert(
                "termsLabel".into(),
                "Say what the terms link is called, like T&C apply.".into(),
            );
        }
        if url.is_empty() && !label.is_empty() {
            e.insert("termsUrl".into(), "Say where the terms are.".into());
        }
    } else {
        let mut pages = Vec::new();
        for p in tags(&d.values, "pages") {
            let p = p.to_lowercase();
            if !page_pattern(&p) {
                e.insert(
                    "pages".into(),
                    format!("“{p}” is not a page. Use / or /pricing, or /blog/* for every page under /blog."),
                );
            } else if !pages.contains(&p) {
                pages.push(p);
            }
        }
        if pages.len() > 30 {
            e.insert("pages".into(), "Use 30 pages or fewer.".into());
        }
        d.values.insert("pages".into(), json!(pages));
        if kind_of_style(&d.values) == "image" {
            if d.text("imageUrl").trim().is_empty() {
                e.insert(
                    "imageUrl".into(),
                    "Add the picture for wide screens.".into(),
                );
            }
            picture(&mut e, d, "imageUrl");
            picture(&mut e, d, "imageMobileUrl");
            if d.text("imageAlt").trim().is_empty() {
                e.insert(
                    "imageAlt".into(),
                    "Say what the picture says, for people who cannot see it.".into(),
                );
            }
            too_long(&mut e, d, "imageAlt", ALT_MAX, "This");
        } else {
            if d.text("heading").trim().is_empty() {
                e.insert("heading".into(), "Write the heading.".into());
            }
            too_long(&mut e, d, "heading", HEADING_MAX, "The heading");
            too_long(&mut e, d, "text", BODY_MAX, "The text");
            if !d.text("buttonUrl").trim().is_empty() && d.text("buttonLabel").trim().is_empty() {
                e.insert(
                    "buttonLabel".into(),
                    "Say what the button is called.".into(),
                );
            }
        }
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let id = if d.was("trackingId").is_empty() {
        new_tracking_id(records, &d.org, &kind).await?
    } else {
        d.was("trackingId").to_owned()
    };
    d.values.insert("trackingId".into(), json!(id));
    Ok(())
}

fn kind_of_style(values: &Map<String, Value>) -> &str {
    choice(values, "style", &["plain", "image"], "plain")
}

// ---- MCP ----

macro_rules! args {
    ($name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

args!(DaysArgs {
    /// How many days back the counts reach, 7 to 400. 30 when left out.
    #[serde(default)]
    days: Option<i64>,
});
args!(BannerArgs {
    /// The banner's record id, from list_banners.
    banner: String,
});
args!(SaveArgs {
    /// The banner to change; a new one is made when left out.
    #[serde(default)]
    banner: Option<String>,
    /// The fields to set, by key, as list_banners shows them: placement (strip or page, for a new one), title, text, icon, theme, animation, buttonUrl, buttonLabel, termsUrl, termsLabel, pages, position, style, heading, imageUrl, imageMobileUrl, imageAlt, alsoOn, site, priority, dismissible, active, startsAt, endsAt.
    values: Map<String, Value>,
});
args!(EnabledArgs {
    /// The banner's record id.
    banner: String,
    /// On shows it on its sites at once; off takes it away.
    enabled: bool,
});
args!(PriorityArgs {
    /// The banner's record id.
    banner: String,
    /// 0 to 9999. The higher one shows first.
    priority: i64,
});

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_banners",
            "Every top strip and page banner, strips first and the higher priority first, with its tracking id, the sites it shows on and what visitors who allowed analytics did in the last days: impressions, clicks, link clicks, terms clicks, closes and CTR.",
            |call: ToolCall, a: DaysArgs| async move {
                table(&call.state.records, &call.org, a.days).await
            },
        )
        .for_members(),
        McpTool::write(
            "create_banner",
            "Makes a top strip or a page banner with its own tracking id. Turn it on (active) only when it should show on its sites at once.",
            |call: ToolCall, a: SaveArgs| async move {
                if a.banner.is_some() {
                    return Err(invalid("banner", "Use update_banner to change a banner."));
                }
                let by = &call.actor.email;
                let made = save(&call.state.records, &call.org, None, &a.values, by).await?;
                Ok(view(&made))
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "update_banner",
            "Changes the fields you name of a banner. Its kind and tracking id never change. A banner that is on changes on its sites at once.",
            |call: ToolCall, a: SaveArgs| async move {
                let Some(id) = a.banner.as_deref() else {
                    return Err(invalid("banner", "Say which banner to change."));
                };
                let by = &call.actor.email;
                let saved = save(&call.state.records, &call.org, Some(id), &a.values, by).await?;
                Ok(view(&saved))
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "set_banner_enabled",
            "Switches a banner on or off. On, it shows on its sites at once.",
            |call: ToolCall, a: EnabledArgs| async move {
                let by = &call.actor.email;
                let r = enable(&call.state.records, &call.org, &a.banner, a.enabled, by).await?;
                Ok(view(&r))
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "set_banner_priority",
            "Puts a banner at a priority from 0 to 9999: when several show together the higher one comes first.",
            |call: ToolCall, a: PriorityArgs| async move {
                let by = &call.actor.email;
                let r = reorder(&call.state.records, &call.org, &a.banner, a.priority, by).await?;
                Ok(view(&r))
            },
        )
        .for_members(),
        McpTool::write(
            "delete_banner",
            "Deletes a banner. It goes off its sites at once; its counts are kept for 400 days.",
            |call: ToolCall, a: BannerArgs| async move {
                let by = &call.actor.email;
                delete(&call.state.records, &call.org, &a.banner, by).await?;
                Ok(json!({ "ok": true }))
            },
        )
        .confirmed()
        .for_members(),
    ]
}

#[cfg(test)]
mod unit {
    use super::*;

    fn patterns(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_banner_is_on_the_pages_it_names() {
        assert!(on_page(&[], "/anything"));
        assert!(on_page(&patterns(&["/"]), "/"));
        assert!(!on_page(&patterns(&["/"]), "/pricing"));
        assert!(on_page(&patterns(&["/pricing"]), "/pricing/"));
        assert!(on_page(&patterns(&["/blog/*"]), "/blog/our-launch"));
        assert!(!on_page(&patterns(&["/blog/*"]), "/blog"));
        assert!(!on_page(&patterns(&["/blog/*"]), "/blogs/x"));
        assert!(on_page(&patterns(&["/about", "/blog/*"]), "/BLOG/a"));
    }

    #[test]
    fn page_patterns_are_paths_with_a_star_at_the_end() {
        for ok in ["/", "/pricing", "/blog/*", "/*"] {
            assert!(page_pattern(ok), "{ok}");
        }
        for bad in ["pricing", "/a b", "/bl*og", "/blog*", "/*/x", ""] {
            assert!(!page_pattern(bad), "{bad}");
        }
    }

    #[test]
    fn the_middle_is_between_two_sections() {
        let html =
            "<section>a</section><div><p>b</p></div><section>c</section><section>d</section>";
        let cut = middle_at(html);
        assert_eq!(&html[..cut], "<section>a</section><div><p>b</p></div>");
        assert_eq!(middle_at("<section>one</section>"), 22);
        assert_eq!(middle_at("text only"), 9);
        assert_eq!(middle_at("<p>a</p><br><!-- <b> --><img src=x><p>b</p>"), 8);
    }

    #[test]
    fn a_link_carries_the_tracking_id() {
        assert_eq!(tracked("/join", "TS-A1"), "/join?banner=TS-A1");
        assert_eq!(
            tracked("/join?x=1#top", "TS-A1"),
            "/join?x=1&banner=TS-A1#top"
        );
        assert_eq!(tracked("mailto:a@b.co", "TS-A1"), "mailto:a@b.co");
    }

    #[test]
    fn ctr_is_clicks_for_every_hundred_impressions() {
        let f = Figures {
            impressions: 300,
            clicks: 7,
            ..Figures::default()
        };
        assert!((f.ctr() - 2.33).abs() < 1e-9);
        assert!(Figures::default().ctr().abs() < 1e-9);
    }
}
