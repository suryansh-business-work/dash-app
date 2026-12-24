//! Live blocks: parts of a design that fill themselves when the page is served. The designer writes
//! `<cms-live data-kind="posts" data-options="{…}"></cms-live>`; this server swaps it for ready HTML: the latest posts,
//! open jobs, offers, plans, videos, a form, and on a collection's own pages its items, its pager and the fields of one item.
//! Everything people wrote is escaped here, and a text with formatting holds no scripts.

use crate::items::{Shelf, label, published};
use crate::pricing::{self, Look};
use crate::profiles;
use crate::routes::{live, member};
use crate::rules::{self, text};
use crate::settings;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

/// The styles of the designer's sections, columns, cards and forms; a site's own CSS comes after it.
pub const BLOCK_CSS: &str = include_str!("blocks.css");
/// What sends the forms of a page.
pub const FORM_JS: &str = include_str!("forms.js");

/// Live blocks one page may hold; more are left out.
const MOST: usize = 40;
const PAGE: usize = 12;
const PAGE_MAX: usize = 48;

type Options = Map<String, Value>;

static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"<cms-live data-kind="([a-z]+)" data-options="([^"]*)"></cms-live>"#)
        .expect("live tag")
});

/// A live block as the designer writes it.
pub fn tag(kind: &str, options: &Value) -> String {
    format!(
        "<cms-live data-kind=\"{kind}\" data-options=\"{}\"></cms-live>",
        escape(&options.to_string())
    )
}

fn options_of(attribute: &str) -> Options {
    let plain = attribute
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    serde_json::from_str(&plain).unwrap_or_default()
}

/// What a collection's own page is showing.
#[derive(Debug, Clone)]
pub enum Shown {
    List {
        collection: String,
        /// The list's own address.
        path: String,
        items: Vec<Value>,
        page: usize,
        category: String,
    },
    Item {
        collection: String,
        path: Option<String>,
        item: Value,
    },
}

/// Where the blocks are drawn.
pub struct Place<'a> {
    pub records: &'a Records,
    pub org: &'a str,
    pub site: Option<&'a RecordView>,
    pub shown: Option<&'a Shown>,
}

/// How many items the design's own list shows on one page.
pub fn page_size(html: &str) -> usize {
    TAG.captures_iter(html)
        .find(|c| &c[1] == "items")
        .map_or(PAGE, |c| {
            count(&options_of(&c[2]), "pageSize", PAGE, PAGE_MAX)
        })
}

/// `html` with every live block filled in. A block that does not exist is left out.
pub async fn fill(place: &Place<'_>, html: &str) -> ApiResult<String> {
    let size = page_size(html);
    let mut out = String::new();
    let mut last = 0;
    for (n, caps) in TAG.captures_iter(html).enumerate() {
        let whole = caps.get(0).expect("match");
        out.push_str(&html[last..whole.start()]);
        last = whole.end();
        if n < MOST {
            out.push_str(&one(place, &caps[1], &options_of(&caps[2]), size).await?);
        }
    }
    out.push_str(&html[last..]);
    Ok(out)
}

async fn one(place: &Place<'_>, kind: &str, o: &Options, size: usize) -> ApiResult<String> {
    Ok(match kind {
        "posts" => posts(place, o).await?,
        "jobs" => jobs(place, o).await?,
        "offers" => offers(place, o).await?,
        "plans" => plans(place, o).await?,
        "social" => social(place, o).await?,
        "videos" => videos(place, o).await?,
        "video" => video(o),
        "form" => form(place, o).await?,
        "items" => items(place, o, size),
        "pager" => pager(place, size),
        "categories" => categories(place),
        "field" => field(place, o),
        _ => String::new(),
    })
}

// ---- Options ----

fn count(o: &Options, key: &str, normal: usize, most: usize) -> usize {
    o.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .map_or(normal, |n| n.clamp(1, most))
}

/// A switch that is on unless it is turned off.
fn on(o: &Options, key: &str) -> bool {
    o.get(key).and_then(Value::as_bool) != Some(false)
}

fn word<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

// ---- Small parts ----

pub fn href(url: &str) -> String {
    let url = url.trim();
    escape(if rules::is_nav_url(url) { url } else { "#" })
}

/// A picture's address, when a page may load it.
pub fn source(url: Option<&str>) -> Option<String> {
    url.filter(|u| rules::is_https_or_site_path(u) || rules::is_own_file(u))
        .map(escape)
}

fn empty(o: &Options) -> String {
    let words = text(o, "empty").unwrap_or_else(|| "Nothing here yet.".into());
    format!("<p class=\"cms-empty\">{}</p>", escape(&words))
}

/// Opens a list of cards in the layout the block asks for.
fn cards(o: &Options, columns: usize) -> String {
    match text(o, "layout").as_deref() {
        Some("list") => "<ul class=\"cms-cards cms-rows\">".into(),
        Some("slider") => "<ul class=\"cms-cards cms-slider\" tabindex=\"0\">".into(),
        _ => format!(
            "<ul class=\"cms-cards\" style=\"--cms-cols:{}\">",
            count(o, "columns", columns, 4)
        ),
    }
}

fn meta(item: &Value) -> Option<String> {
    let day = word(item, "publishDate").map(rules::long_day);
    let parts: Vec<String> = [
        day.as_deref(),
        word(item, "author").or_else(|| word(item, "outlet")),
        word(item, "categoryLabel"),
    ]
    .into_iter()
    .flatten()
    .map(escape)
    .collect();
    (!parts.is_empty()).then(|| format!("<p class=\"cms-meta\">{}</p>", parts.join(" · ")))
}

fn price(item: &Value) -> Option<String> {
    let amount = word(item, "priceText")?;
    let note = word(item, "priceNote")
        .map(|n| format!(" <span class=\"cms-meta\">{}</span>", escape(n)))
        .unwrap_or_default();
    Some(format!(
        "<p class=\"cms-price\">{}{note}</p>",
        escape(amount)
    ))
}

fn soon(item: &Value) -> &'static str {
    if item["comingSoon"] == true {
        "<span class=\"cms-badge\">Coming soon</span>"
    } else {
        ""
    }
}

/// One item in a list: its picture, when and who, its title and a few words.
fn card(item: &Value, o: &Options, heading: u8) -> String {
    let title = escape(word(item, "title").unwrap_or_default());
    let link = word(item, "path").map(href);
    let picture = source(word(item, "image"))
        .filter(|_| on(o, "picture"))
        .map(|src| format!("<img src=\"{src}\" alt=\"\" loading=\"lazy\">"));
    let mut out = String::from("<li class=\"cms-card\">");
    match (&link, &picture) {
        // The title holds the link people and screen readers use.
        (Some(to), Some(img)) => {
            let _ = write!(
                out,
                "<a href=\"{to}\" tabindex=\"-1\" aria-hidden=\"true\">{img}</a>"
            );
        }
        (None, Some(img)) => out.push_str(img),
        (_, None) => {}
    }
    out.push_str("<div class=\"cms-card-text\">");
    out.push_str(soon(item));
    if on(o, "date")
        && let Some(m) = meta(item)
    {
        out.push_str(&m);
    }
    let name = link.map_or_else(
        || title.clone(),
        |to| format!("<a href=\"{to}\">{title}</a>"),
    );
    let _ = write!(out, "<h{heading}>{name}</h{heading}>");
    if on(o, "summary")
        && let Some(s) = word(item, "summary")
    {
        let _ = write!(out, "<p>{}</p>", escape(s));
    }
    out.push_str(&price(item).unwrap_or_default());
    out.push_str("</div></li>");
    out
}

// ---- Lists ----

/// The newest of a collection, the solutions or the products.
async fn posts(p: &Place<'_>, o: &Options) -> ApiResult<String> {
    let from = text(o, "source").unwrap_or_else(|| "blog".into());
    if from == "careers" {
        return jobs(p, o).await;
    }
    let shelf = Shelf::open(p.records, p.org, p.site, &from).await?;
    let category = text(o, "category");
    let tag = text(o, "tag");
    // An item does not list itself among the others.
    let itself = match p.shown {
        Some(Shown::Item { item, .. }) => item["id"].as_str(),
        _ => None,
    };
    let list: Vec<Value> = shelf
        .all(p.records, p.org)
        .into_iter()
        .filter(|i| itself.is_none() || i["id"].as_str() != itself)
        .filter(|i| category.is_none() || word(i, "category") == category.as_deref())
        .filter(|i| {
            tag.as_ref().is_none_or(|t| {
                i["tags"].as_array().is_some_and(|a| {
                    a.iter()
                        .any(|x| x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(t)))
                })
            })
        })
        .take(count(o, "count", 3, PAGE_MAX))
        .collect();
    if list.is_empty() {
        return Ok(empty(o));
    }
    let drawn: String = list.iter().map(|i| card(i, o, 3)).collect();
    Ok(format!("{}{drawn}</ul>", cards(o, 3)))
}

/// The roles people can apply for now.
async fn jobs(p: &Place<'_>, o: &Options) -> ApiResult<String> {
    let shelf = Shelf::open(p.records, p.org, p.site, "careers").await?;
    let department = text(o, "category");
    let list: Vec<Value> = shelf
        .all(p.records, p.org)
        .into_iter()
        .filter(|i| i["module"] == "jobs")
        .filter(|i| department.is_none() || word(i, "category") == department.as_deref())
        .take(count(o, "count", 10, PAGE_MAX))
        .collect();
    if list.is_empty() {
        return Ok(empty(o));
    }
    let mut out = cards(o, 2);
    for i in &list {
        let title = escape(word(i, "title").unwrap_or_default());
        let name = word(i, "path").map_or_else(
            || title.clone(),
            |to| format!("<a href=\"{}\">{title}</a>", href(to)),
        );
        let facts: Vec<String> = ["Department", "Location", "Type", "Work"]
            .iter()
            .filter_map(|k| i["fields"][k].as_str().map(escape))
            .collect();
        let _ = write!(
            out,
            "<li class=\"cms-card\"><div class=\"cms-card-text\"><h3>{name}</h3><p class=\"cms-meta\">{}</p>",
            facts.join(" · ")
        );
        if on(o, "summary")
            && let Some(s) = word(i, "summary")
        {
            let _ = write!(out, "<p>{}</p>", escape(s));
        }
        out.push_str("</div></li>");
    }
    Ok(out + "</ul>")
}

/// Is this record for the site being drawn? One without a site is for all of them.
fn for_site(r: &RecordView, site: Option<&RecordView>) -> bool {
    text(&r.values, "site").is_none_or(|s| site.is_some_and(|x| x.id == s))
}

/// Whether the record's own dates (`startsAt`, `endsAt`) let it run at `now`.
pub fn runs_at(r: &RecordView, now: i64) -> bool {
    let at = |key: &str| text(&r.values, key).and_then(|t| rules::instant(&t));
    at("startsAt").is_none_or(|t| t <= now) && at("endsAt").is_none_or(|t| t > now)
}

/// The offers that run now on `site`, in their order.
pub async fn running(
    records: &Records,
    org: &str,
    site: Option<&RecordView>,
) -> ApiResult<Vec<RecordView>> {
    let now = rules::now_millis();
    let mut on = Map::new();
    on.insert("active".into(), json!(true));
    let mut list: Vec<RecordView> = records
        .all(org, "offers", &on)
        .await?
        .into_iter()
        .filter(|r| !crate::banners::is_banner(r))
        .filter(|r| for_site(r, site))
        .filter(|r| runs_at(r, now))
        .collect();
    let order = |r: &RecordView| rules::number(&r.values, "sortOrder").unwrap_or(f64::MAX);
    list.sort_by(|a, b| order(a).total_cmp(&order(b)));
    Ok(list)
}

async fn offers(p: &Place<'_>, o: &Options) -> ApiResult<String> {
    let list = running(p.records, p.org, p.site).await?;
    let mut out = String::new();
    for r in list.iter().take(count(o, "count", 3, 12)) {
        let v = &r.values;
        out.push_str("<li class=\"cms-card\">");
        if let Some(src) = source(text(v, "imageUrl").as_deref()) {
            let _ = write!(out, "<img src=\"{src}\" alt=\"\" loading=\"lazy\">");
        }
        out.push_str("<div class=\"cms-card-text\">");
        if let Some(b) = text(v, "badge") {
            let _ = write!(out, "<span class=\"cms-badge\">{}</span>", escape(&b));
        }
        let title = text(v, "title").unwrap_or_default();
        let _ = write!(out, "<h3>{}</h3>", escape(&title));
        if let Some(t) = text(v, "text") {
            let _ = write!(out, "<p>{}</p>", escape(&t).replace('\n', "<br>"));
        }
        if let Some(c) = text(v, "code") {
            let code = escape(&c);
            let _ = write!(out, "<p>Code <span class=\"cms-code\">{code}</span></p>");
        }
        if let Some(e) = text(v, "endsAt") {
            let day = rules::long_day(&e);
            let _ = write!(out, "<p class=\"cms-meta\">Until {day}</p>");
        }
        if let Some(url) = text(v, "buttonUrl") {
            let name = text(v, "buttonLabel").unwrap_or_else(|| "See the offer".into());
            let _ = write!(
                out,
                "<a class=\"button\" href=\"{}\">{}</a>",
                href(&url),
                escape(&name)
            );
        }
        out.push_str("</div></li>");
    }
    // Between two offers the page shows nothing, unless the block has words for it.
    if out.is_empty() {
        return Ok(text(o, "empty").map(|_| empty(o)).unwrap_or_default());
    }
    Ok(format!("{}{out}</ul>", cards(o, 3)))
}

/// The plans of the organization, as Admin keeps them.
async fn plans(p: &Place<'_>, o: &Options) -> ApiResult<String> {
    let url = text(o, "url").map(|u| href(&u));
    let look = Look {
        columns: count(o, "columns", 3, 4),
        url: url.as_deref(),
        benefits: on(o, "benefits"),
        table: o.get("table").and_then(Value::as_bool) == Some(true),
    };
    let list = pricing::list(p.records, p.org).await?;
    let currency = p.records.currency(p.org);
    Ok(pricing::draw(&list, &currency, &look).unwrap_or_else(|| empty(o)))
}

/// Links to the organization's social accounts, as Marketing keeps them; without any it shows nothing at all, unless
/// the block has words for it.
async fn social(p: &Place<'_>, o: &Options) -> ApiResult<String> {
    let names = o.get("names").and_then(Value::as_bool) == Some(true);
    let links = profiles::draw(p.records, p.org, names).await?;
    Ok(links.unwrap_or_else(|| text(o, "empty").map(|_| empty(o)).unwrap_or_default()))
}

// ---- Videos ----

static YOUTUBE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"^https://(?:(?:www\.|m\.)?youtube(?:-nocookie)?\.com/(?:watch\?(?:[^#]*&)?v=|embed/|shorts/|live/)|youtu\.be/)([A-Za-z0-9_-]{6,20})(?:[?&#/].*)?$",
    )
    .expect("youtube pattern")
});
static VIMEO: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"^https://(?:www\.|player\.)?vimeo\.com/(?:video/)?([0-9]{5,12})(?:[?#/].*)?$",
    )
    .expect("vimeo pattern")
});

/// How a video is shown: another site's player or the file itself.
#[derive(Debug, PartialEq, Eq)]
pub enum Player {
    Frame(String),
    File(String),
}

/// A YouTube or Vimeo address, or a video file on https; none for anything else.
pub fn player(url: &str) -> Option<Player> {
    let url = url.trim();
    if let Some(c) = YOUTUBE.captures(url) {
        return Some(Player::Frame(format!(
            "https://www.youtube-nocookie.com/embed/{}",
            &c[1]
        )));
    }
    if let Some(c) = VIMEO.captures(url) {
        return Some(Player::Frame(format!(
            "https://player.vimeo.com/video/{}",
            &c[1]
        )));
    }
    let file = url::Url::parse(url).ok()?;
    let name = file.path().to_lowercase();
    let plays = [".mp4", ".webm", ".m4v", ".mov"]
        .iter()
        .any(|end| name.ends_with(end));
    let own = rules::is_own_file(url);
    ((file.scheme() == "https" || own) && plays).then(|| Player::File(url.to_owned()))
}

/// How a video block plays. One that starts by itself is silent, as browsers allow only that.
#[derive(Clone, Copy)]
struct Plays {
    alone: bool,
    again: bool,
}

impl Plays {
    fn of(o: &Options) -> Self {
        Self {
            alone: rules::flag(o, "autoplay"),
            again: rules::flag(o, "loop"),
        }
    }

    /// The same for another site's player, which is told in its address.
    fn frame(self, mut src: String) -> String {
        let youtube = src.contains("youtube");
        let id = src.rsplit('/').next().unwrap_or_default().to_owned();
        let mut asked = Vec::new();
        if self.alone {
            let mute = if youtube { "mute=1" } else { "muted=1" };
            asked.extend([
                "autoplay=1".to_owned(),
                mute.to_owned(),
                "playsinline=1".to_owned(),
            ]);
        }
        if self.again {
            asked.push("loop=1".into());
        }
        if self.again && youtube {
            // YouTube repeats only a playlist: here one of this video.
            asked.push(format!("playlist={id}"));
        }
        if !asked.is_empty() {
            let _ = write!(src, "?{}", asked.join("&"));
        }
        src
    }

    fn file(self) -> String {
        let alone = if self.alone { " autoplay muted" } else { "" };
        let again = if self.again { " loop" } else { "" };
        format!("{alone}{again}")
    }
}

/// `captions` is the player's `data-cms-captions` attribute, or nothing (`captions::attribute`).
fn video_html(
    url: &str,
    title: &str,
    poster: Option<&str>,
    upright: bool,
    plays: Plays,
    captions: &str,
) -> Option<String> {
    let shape = if upright {
        "cms-video cms-upright"
    } else {
        "cms-video"
    };
    let title = escape(if title.is_empty() { "Video" } else { title });
    Some(match player(url)? {
        Player::Frame(src) => format!(
            "<div class=\"{shape}\"><iframe src=\"{}\" title=\"{title}\" loading=\"lazy\" allow=\"autoplay; encrypted-media; picture-in-picture; fullscreen\" allowfullscreen referrerpolicy=\"strict-origin-when-cross-origin\"></iframe></div>",
            escape(&plays.frame(src))
        ),
        Player::File(src) => {
            let poster = source(poster)
                .map(|p| format!(" poster=\"{p}\""))
                .unwrap_or_default();
            format!(
                "<div class=\"{shape}\"><video src=\"{}\" title=\"{title}\" controls playsinline preload=\"metadata\"{}{poster}{captions}></video></div>",
                escape(&src),
                plays.file()
            )
        }
    })
}

fn video(o: &Options) -> String {
    let (url, title) = (text(o, "url"), text(o, "title"));
    let poster = text(o, "poster");
    let upright = rules::flag(o, "upright");
    video_html(
        &url.unwrap_or_default(),
        &title.unwrap_or_default(),
        poster.as_deref(),
        upright,
        Plays::of(o),
        "",
    )
    .unwrap_or_default()
}

async fn videos(p: &Place<'_>, o: &Options) -> ApiResult<String> {
    let kind = text(o, "kind").unwrap_or_else(|| "video".into());
    let topic = text(o, "topic");
    let plays = Plays::of(o);
    let list = published(p.records, p.org, "videos", Map::new()).await?;
    let mut out = String::new();
    let chosen: Vec<&RecordView> = list
        .iter()
        .filter(|r| for_site(r, p.site))
        .filter(|r| text(&r.values, "kind").as_deref() == Some(kind.as_str()))
        .filter(|r| topic.is_none() || text(&r.values, "topic") == topic)
        .take(count(o, "count", 6, 24))
        .collect();
    let ids: Vec<String> = chosen.iter().map(|r| r.id.clone()).collect();
    let mut said = crate::captions::ready(p.records, p.org, &ids).await?;
    for r in chosen {
        let v = &r.values;
        let title = text(v, "title").unwrap_or_default();
        let url = text(v, "url").unwrap_or_default();
        let poster = text(v, "posterUrl");
        let langs = said.remove(&r.id).unwrap_or_default();
        let captions = crate::captions::attribute(p.org, &r.id, &langs);
        let upright = kind == "reel";
        let Some(player) = video_html(&url, &title, poster.as_deref(), upright, plays, &captions)
        else {
            continue;
        };
        let _ = write!(
            out,
            "<li class=\"cms-card\">{player}<div class=\"cms-card-text\"><h3>{}</h3>",
            escape(&title)
        );
        if on(o, "summary")
            && let Some(s) = text(v, "summary")
        {
            let _ = write!(out, "<p>{}</p>", escape(&s));
        }
        out.push_str("</div></li>");
    }
    if out.is_empty() {
        return Ok(empty(o));
    }
    Ok(format!("{}{out}</ul>", cards(o, 3)))
}

// ---- Forms ----

struct Input<'a> {
    name: &'a str,
    label: &'a str,
    kind: &'a str,
    required: bool,
    /// What the browser may fill in by itself.
    fills: &'a str,
}

fn input(i: &Input) -> String {
    let must = if i.required { " required" } else { "" };
    let label = escape(i.label);
    let name = i.name;
    match i.kind {
        "textarea" => format!(
            "<label>{label}<textarea name=\"{name}\" rows=\"5\" maxlength=\"5000\"{must}></textarea></label>"
        ),
        "file" => format!(
            "<label>{label}<input type=\"file\" name=\"{name}\"{must}{}></label>",
            if name == "files" {
                " multiple"
            } else {
                " accept=\".pdf,.doc,.docx\""
            }
        ),
        kind => format!(
            "<label>{label}<input type=\"{kind}\" name=\"{name}\" autocomplete=\"{}\" maxlength=\"300\"{must}></label>",
            i.fills
        ),
    }
}

/// A form visitors fill in: a message, the newsletter, or an application for the job the page shows.
async fn form(p: &Place<'_>, o: &Options) -> ApiResult<String> {
    let what = text(o, "form").unwrap_or_else(|| "contact".into());
    let api = format!("{}/api/public/o/{}", portal_url("website"), p.org);
    let field = |name, label, kind, required, fills| Input {
        name,
        label,
        kind,
        required,
        fills,
    };
    let wants = |key: &str| rules::flag(o, key);
    let name = field("name", "Name", "text", true, "name");
    let email = field("email", "Email", "email", true, "email");
    let (to, kind, send, inputs) = match what.as_str() {
        "newsletter" => {
            let mut inputs = vec![email];
            if wants("name") {
                inputs.insert(0, field("name", "Name", "text", false, "name"));
            }
            let to = format!("{api}/newsletter");
            (to, "website-page".to_owned(), "Subscribe", inputs)
        }
        "application" => {
            // The form is for the role the page shows; anywhere else it names one.
            let slug = match p.shown {
                Some(Shown::Item { item, .. }) if item["open"] == false => {
                    return Ok("<p class=\"cms-empty\">This role is closed.</p>".into());
                }
                Some(Shown::Item { item, .. }) => word(item, "job").map(str::to_owned),
                _ => text(o, "job"),
            };
            let Some(slug) = slug.filter(|s| !s.contains(['/', '"', '<', '?', '#'])) else {
                return Ok(String::new());
            };
            let (careers, _) = crate::routes::career_settings(p.records, p.org).await?;
            let inputs = vec![
                name,
                email,
                field("phone", "Phone", "tel", careers.require_phone, "tel"),
                field(
                    "resumeFile",
                    "Resume (PDF or Word)",
                    "file",
                    careers.require_resume,
                    "",
                ),
                field("portfolioUrl", "Link to your work", "url", false, "url"),
                field("experience", "Your experience in years", "text", false, ""),
                field("noticePeriod", "Your notice period", "text", false, ""),
                field("expectedPay", "The pay you expect", "text", false, ""),
                field(
                    "coverNote",
                    "Why you, in a few words",
                    "textarea",
                    false,
                    "",
                ),
            ];
            let to = format!("{api}/jobs/{slug}/apply");
            (to, String::new(), "Apply", inputs)
        }
        _ => {
            let mut inputs = vec![name, email];
            if wants("phone") {
                inputs.push(field("phone", "Phone", "tel", false, "tel"));
            }
            if wants("company") {
                inputs.push(field("company", "Company", "text", false, "organization"));
            }
            inputs.push(field("message", "Message", "textarea", true, ""));
            if settings::load(p.records, p.org).await?.allow_files {
                inputs.push(field("files", "Files", "file", false, ""));
            }
            let kind = text(o, "formType")
                .filter(|k| ["contact", "demo", "quote", "other"].contains(&k.as_str()))
                .unwrap_or_else(|| "contact".into());
            (format!("{api}/contact"), kind, "Send", inputs)
        }
    };
    let fields: String = inputs.iter().map(input).collect();
    let button = text(o, "button").unwrap_or_else(|| send.into());
    let thanks = text(o, "thanks").unwrap_or_default();
    Ok(format!(
        "<form class=\"cms-form\" data-cms-form=\"{}\" data-cms-api=\"{}\" data-cms-to=\"{}\" data-cms-type=\"{kind}\" data-cms-thanks=\"{}\">{fields}\
         <div class=\"cms-trap\" aria-hidden=\"true\"><label>Leave this empty<input name=\"website\" tabindex=\"-1\" autocomplete=\"off\"></label></div>\
         <label data-cms-question hidden><span></span><input name=\"answer\" inputmode=\"numeric\" autocomplete=\"off\"></label>\
         <button type=\"submit\">{}</button><p data-cms-status role=\"status\"></p></form>",
        escape(&what),
        escape(&api),
        escape(&to),
        escape(&thanks),
        escape(&button),
    ))
}

// ---- A collection's own pages ----

fn items(p: &Place<'_>, o: &Options, size: usize) -> String {
    let Some(Shown::List { items, page, .. }) = p.shown else {
        return String::new();
    };
    let drawn: String = items
        .iter()
        .skip((page - 1) * size)
        .take(size)
        .map(|i| card(i, o, 2))
        .collect();
    if drawn.is_empty() {
        return empty(o);
    }
    format!("{}{drawn}</ul>", cards(o, 3))
}

fn address(path: &str, category: &str, page: usize) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    if !category.is_empty() {
        q.append_pair("category", category);
    }
    if page > 1 {
        q.append_pair("page", &page.to_string());
    }
    let q = q.finish();
    escape(&if q.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{q}")
    })
}

fn pager(p: &Place<'_>, size: usize) -> String {
    let Some(Shown::List {
        items,
        page,
        path,
        category,
        ..
    }) = p.shown
    else {
        return String::new();
    };
    let pages = items.len().div_ceil(size);
    if pages < 2 {
        return String::new();
    }
    let mut out = String::from("<nav class=\"cms-pager\" aria-label=\"Pages\">");
    if *page > 1 {
        let to = address(path, category, page - 1);
        let _ = write!(out, "<a rel=\"prev\" href=\"{to}\">Previous</a>");
    }
    let _ = write!(out, "<span>Page {page} of {pages}</span>");
    if *page < pages {
        let to = address(path, category, page + 1);
        let _ = write!(out, "<a rel=\"next\" href=\"{to}\">Next</a>");
    }
    out + "</nav>"
}

/// The categories the collection has items in, to pick one.
fn categories(p: &Place<'_>) -> String {
    let Some(Shown::List {
        items,
        path,
        category,
        ..
    }) = p.shown
    else {
        return String::new();
    };
    let mut found: BTreeMap<&str, &str> = BTreeMap::new();
    for i in items {
        if let (Some(value), Some(name)) = (word(i, "category"), word(i, "categoryLabel")) {
            found.insert(value, name);
        }
    }
    if category.is_empty() && found.len() < 2 {
        return String::new();
    }
    let mut out = String::from("<nav aria-label=\"Categories\"><ul class=\"cms-tags\">");
    let mut link = |value: &str, name: &str| {
        let here = if value == category {
            " aria-current=\"true\""
        } else {
            ""
        };
        let to = address(path, value, 1);
        let name = escape(name);
        let _ = write!(out, "<li><a href=\"{to}\"{here}>{name}</a></li>");
    };
    link("", "All");
    for (value, name) in found {
        link(value, name);
    }
    out + "</ul></nav>"
}

/// What a collection's pages are called until their template says otherwise.
pub fn collection_title(collection: &str) -> &'static str {
    match collection {
        "blog" => "Blog",
        "careers" => "Careers",
        "newsletter" => "Newsletter",
        "case-studies" => "Case studies",
        "newsroom" => "Newsroom",
        "products" => "Products",
        _ => "",
    }
}

/// One field of the item the page shows; the title works on a list too.
fn field(p: &Place<'_>, o: &Options) -> String {
    let key = text(o, "field").unwrap_or_default();
    let (item, back) = match p.shown {
        Some(Shown::Item {
            item,
            path,
            collection,
        }) => (item, path.as_ref().map(|b| (b, collection))),
        Some(Shown::List { collection, .. }) if key == "title" => {
            return format!(
                "<h1 class=\"cms-title\">{}</h1>",
                collection_title(collection)
            );
        }
        _ => return String::new(),
    };
    let wrap = |open: &str, value: &str, close: &str| format!("{open}{}{close}", escape(value));
    let of = |k: &str| word(item, k);
    match key.as_str() {
        "title" => {
            let name = wrap(
                "<h1 class=\"cms-title\">",
                of("title").unwrap_or_default(),
                "</h1>",
            );
            format!("{name}{}", soon(item))
        }
        "summary" => of("summary")
            .map(|s| wrap("<p class=\"cms-lead\">", s, "</p>"))
            .unwrap_or_default(),
        "image" => source(of("image"))
            .map(|src| format!("<img class=\"cms-cover\" src=\"{src}\" alt=\"\">"))
            .unwrap_or_default(),
        "meta" => meta(item).unwrap_or_default(),
        "price" => price(item).unwrap_or_default(),
        "body" => {
            let body = rules::calm_html(item["html"].as_str().unwrap_or_default());
            format!("<div class=\"cms-body\">{body}</div>")
        }
        "features" | "tags" => {
            let list: String = item[key.as_str()]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|x| match key.as_str() {
                    "tags" => wrap("<li><span>", x, "</span></li>"),
                    _ => wrap("<li>", x, "</li>"),
                })
                .collect();
            let class = if key == "tags" {
                "cms-tags"
            } else {
                "cms-features"
            };
            if list.is_empty() {
                list
            } else {
                format!("<ul class=\"{class}\">{list}</ul>")
            }
        }
        "facts" => {
            let row = |k: &str, v: &str| format!("<dt>{}</dt><dd>{}</dd>", escape(k), escape(v));
            // A job's facts have an order; an entry's own fields have only names.
            let rows: String = match item["facts"].as_array() {
                Some(list) => list
                    .iter()
                    .filter_map(|x| Some(row(x[0].as_str()?, x[1].as_str()?)))
                    .collect(),
                None => item["fields"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| Some(row(k, v.as_str()?)))
                    .collect(),
            };
            if rows.is_empty() {
                rows
            } else {
                format!("<dl class=\"cms-facts\">{rows}</dl>")
            }
        }
        "buttons" => {
            let links: String = ["button", "secondButton"]
                .iter()
                .filter_map(|k| {
                    let b = &item[k];
                    let to = href(word(b, "url")?);
                    let name = escape(word(b, "label")?);
                    Some(format!("<a class=\"button\" href=\"{to}\">{name}</a>"))
                })
                .collect();
            if links.is_empty() {
                links
            } else {
                format!("<p class=\"cms-buttons\">{links}</p>")
            }
        }
        "back" => back
            .map(|(to, c)| {
                format!(
                    "<p class=\"cms-meta\"><a href=\"{}\">← {}</a></p>",
                    href(to),
                    collection_title(c)
                )
            })
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// The page a collection has until its own is designed.
pub fn standard(kind: &str, collection: &str) -> String {
    let f = |name: &str| tag("field", &json!({ "field": name }));
    if kind == "collection-list" {
        let more = if collection == "newsletter" {
            tag("form", &json!({ "form": "newsletter" }))
        } else {
            String::new()
        };
        return format!(
            "<section class=\"cms-section\"><div class=\"cms-inner\">{}{more}{}{}{}</div></section>",
            f("title"),
            tag("categories", &json!({})),
            tag("items", &json!({})),
            tag("pager", &json!({})),
        );
    }
    let parts: &[&str] = match collection {
        "careers" => &["back", "title", "summary", "image", "facts", "body"],
        "products" => &[
            "back", "image", "title", "price", "summary", "buttons", "features", "body", "tags",
        ],
        _ => &[
            "back", "title", "meta", "image", "summary", "facts", "body", "buttons", "tags",
        ],
    };
    let mut inner: String = parts.iter().map(|x| f(x)).collect();
    if collection == "careers" {
        inner.push_str(&tag("form", &json!({ "form": "application" })));
    }
    format!("<article class=\"cms-section cms-article\">{inner}</article>")
}

/// What a template shows in the designer: the collection's own items, or a made-up one while it has none.
pub async fn sample(
    records: &Records,
    org: &str,
    site: Option<&RecordView>,
    page: &Map<String, Value>,
) -> ApiResult<Option<Shown>> {
    let kind = text(page, "kind").unwrap_or_default();
    let Some(collection) = text(page, "collection").filter(|_| kind.starts_with("collection-"))
    else {
        return Ok(None);
    };
    let shelf = Shelf::open(records, org, site, &collection).await?;
    let path = site.and_then(|s| crate::items::base_of(&s.values, &collection));
    if kind == "collection-list" {
        return Ok(Some(Shown::List {
            path: path.unwrap_or_else(|| "/".into()),
            items: shelf.all(records, org),
            page: 1,
            category: String::new(),
            collection,
        }));
    }
    let item = shelf.one(records, org, None).unwrap_or_else(|| {
        json!({
            "title": "A sample title", "summary": "A few words about it.", "publishDate": rules::now_rfc3339().chars().take(10).collect::<String>(),
            "html": "<p>The text of the item is shown here.</p>", "tags": ["sample"], "features": ["First feature", "Second feature"],
            "button": { "label": "Read more", "url": "#" }, "fields": { "Location": "Anywhere" }, "job": "sample",
        })
    });
    Ok(Some(Shown::Item {
        collection,
        path,
        item,
    }))
}

// ---- The designer ----

/// Every live block and its options, for AI apps that write designs.
pub fn catalogue() -> Value {
    json!({
        "tag": "<cms-live data-kind=\"KIND\" data-options=\"JSON with &quot; for quotes\"></cms-live>",
        "kinds": {
            "posts": "Newest items. source: blog, newsroom, case-studies, newsletter, solutions or products; count; category; tag; layout: grid, list or slider; columns 1 to 4; picture, summary, date: false to hide; empty: words while there are none.",
            "jobs": "Roles open now. count; category: a department; layout; columns; summary: false to hide; empty.",
            "offers": "Offers that run now. count; columns; empty.",
            "plans": "The membership plans kept in Admin, with their prices. url: where the buttons go; columns; benefits: false to hide what each plan gets; table: true to compare them; empty.",
            "social": "Links to the organization's active social accounts, as Marketing keeps them. names: true to add the name of each account; empty: words while there are none, otherwise nothing shows.",
            "videos": "The video library. kind: video or reel; topic; count; layout; columns; summary; autoplay: true to play without sound by itself; loop: true to start again at the end; empty.",
            "video": "One video. url: YouTube, Vimeo or an https video file; title; poster; upright: true for 9:16; autoplay and loop as for videos.",
            "form": "A form. form: contact, newsletter or application; button; thanks; for contact: formType (contact, demo, quote, other), phone, company: true to ask; for newsletter: name: true to ask; for application: job, the slug of the role, outside a job's own page.",
            "items": "Only on a collection's list page: its items. pageSize 1 to 48; layout; columns; picture, summary, date; empty.",
            "pager": "Only on a collection's list page: links to the pages before and after.",
            "categories": "Only on a collection's list page: links to one category.",
            "field": "On a collection's own pages. field: title, summary, image, meta, price, body, features, tags, facts, buttons or back; a list has only title.",
        },
    })
}

#[derive(Deserialize)]
struct Asked {
    kind: String,
    #[serde(default)]
    options: Options,
}

#[derive(Deserialize)]
pub struct Draw {
    /// The site the design belongs to.
    #[serde(default)]
    site: Option<String>,
    /// The page it is, for a collection's template.
    #[serde(default)]
    page: Option<String>,
    blocks: Vec<Asked>,
}

/// Live blocks as they look now, for the designer's preview.
pub async fn draw(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Draw>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    if body.blocks.len() > MOST {
        return Err(ApiError::bad_request("Ask for at most 40 blocks at once."));
    }
    let records = &state.records;
    let site = match &body.site {
        Some(id) => Some(live(records, &org, "sites", id, "Site not found").await?),
        None => None,
    };
    let shown = match &body.page {
        Some(id) => {
            let page = live(records, &org, "pages", id, "Page not found").await?;
            sample(records, &org, site.as_ref(), &page.values).await?
        }
        None => None,
    };
    let place = Place {
        records,
        org: &org,
        site: site.as_ref(),
        shown: shown.as_ref(),
    };
    let size = body
        .blocks
        .iter()
        .find(|b| b.kind == "items")
        .map_or(PAGE, |b| count(&b.options, "pageSize", PAGE, PAGE_MAX));
    let mut drawn = Vec::new();
    for b in &body.blocks {
        drawn.push(one(&place, &b.kind, &b.options, size).await?);
    }
    Ok(Json(json!({ "blocks": drawn })))
}

/// A video's topic by name, for the public list.
pub async fn public_videos(
    records: &Records,
    org: &str,
    site: Option<&RecordView>,
) -> ApiResult<Vec<Value>> {
    let list = published(records, org, "videos", Map::new()).await?;
    let shown: Vec<&RecordView> = list.iter().filter(|r| for_site(r, site)).collect();
    let ids: Vec<String> = shown.iter().map(|r| r.id.clone()).collect();
    let mut said = crate::captions::ready(records, org, &ids).await?;
    Ok(shown
        .into_iter()
        .map(|r| {
            let v = &r.values;
            let captions: Vec<Value> = said
                .remove(&r.id)
                .unwrap_or_default()
                .iter()
                .map(|l| json!({ "language": l, "label": crate::captions::label(l), "vtt": crate::captions::address(org, &r.id, l, "vtt") }))
                .collect();
            json!({
                "id": r.id, "title": text(v, "title"), "kind": text(v, "kind"), "url": text(v, "url"),
                "poster": text(v, "posterUrl"), "summary": text(v, "summary"), "topic": text(v, "topic"),
                "topicLabel": text(v, "topic").map(|t| label(records, org, "videos", "topic", &t)),
                "captions": captions,
            })
        })
        .collect())
}

/// An offer as the public API shows it.
pub fn public_offer(r: &RecordView) -> Value {
    let v = &r.values;
    json!({
        "id": r.id, "title": text(v, "title"), "badge": text(v, "badge"), "text": text(v, "text"), "image": text(v, "imageUrl"),
        "code": text(v, "code"), "startsAt": text(v, "startsAt"), "endsAt": text(v, "endsAt"),
        "button": text(v, "buttonUrl").map(|u| json!({ "label": text(v, "buttonLabel"), "url": u })),
    })
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_video_plays_from_youtube_vimeo_or_a_file_on_https() {
        let frame = |s: &str| Some(Player::Frame(s.to_owned()));
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?t=4&v=dQw4w9WgXcQ&list=x",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "https://youtube.com/shorts/dQw4w9WgXcQ",
        ] {
            assert_eq!(
                player(url),
                frame("https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ"),
                "{url}"
            );
        }
        assert_eq!(
            player("https://vimeo.com/123456789"),
            frame("https://player.vimeo.com/video/123456789")
        );
        assert!(matches!(
            player("https://cdn.acme.com/a/intro.MP4?x=1"),
            Some(Player::File(_))
        ));
        for bad in [
            "http://cdn.acme.com/intro.mp4",
            "https://acme.com/page",
            "javascript:alert(1)//.mp4",
            "https://evil.com/youtube.com/watch?v=dQw4w9WgXcQ",
            "",
        ] {
            assert_eq!(player(bad), None, "{bad}");
        }
    }

    #[test]
    fn options_round_trip_through_the_tag() {
        let o = json!({ "empty": "Nothing \"yet\" & <none>", "count": 4 });
        let html = tag("posts", &o);
        let c = TAG.captures(&html).expect("a tag");
        assert_eq!(Value::Object(options_of(&c[2])), o);
        assert_eq!(page_size(&tag("items", &json!({ "pageSize": 500 }))), 48);
        assert_eq!(page_size("<p></p>"), 12);
        assert!(options_of("not json").is_empty());
    }

    #[test]
    fn a_card_escapes_what_people_wrote() {
        let item = json!({ "title": "<b>Hi</b>", "path": "/blog/hi", "image": "javascript:x", "summary": "a & b", "comingSoon": true });
        let html = card(&item, &Map::new(), 3);
        assert!(
            html.contains("<h3><a href=\"/blog/hi\">&lt;b&gt;Hi&lt;/b&gt;</a></h3>"),
            "{html}"
        );
        assert!(html.contains("a &amp; b") && html.contains("Coming soon"));
        assert!(!html.contains("javascript"));
    }
}
