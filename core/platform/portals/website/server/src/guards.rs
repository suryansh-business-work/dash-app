//! Rules on records written through the generic module API, MCP and workflows (`Extension::before_write`): one domain
//! belongs to one site, a component in use stays, a page goes live only with a published design, content gets its
//! address and publish date by itself and holds no scripts, a video plays and an offer ends after it starts, and a
//! submission is assigned only to a colleague.

use crate::rules::{self, Errors, text};
use crate::{banners, consent, films, languages, live, store, usage};
use axum::http::StatusCode;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

pub async fn check(records: &Records, d: &mut Draft) -> ApiResult<()> {
    match d.module.as_str() {
        "sites" => site(records, d).await,
        "pages" => {
            visibility(d, rules::now_millis())?;
            design_record(records, d).await
        }
        "fragments" => design_record(records, d).await,
        "posts" | "entries" | "press-releases" | "solutions" | "products" => {
            let now = rules::now_millis();
            visibility(d, now)?;
            content(d, now)
        }
        "offers" => offer(records, d).await,
        "videos" => video(d),
        "submissions" => submission(records, d).await,
        "subscribers" => {
            subscriber(d);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn one(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid([(field.to_owned(), message.into())].into())
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn saves(d: &Draft) -> bool {
    matches!(d.kind, WriteKind::Create | WriteKind::Update)
}

fn finish(e: Errors) -> ApiResult<()> {
    if e.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(e))
    }
}

/// "3 pages", "1 component".
fn count(n: usize, one: &str, many: &str) -> Option<String> {
    (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
}

async fn site(records: &Records, d: &mut Draft) -> ApiResult<()> {
    let own = d.current.as_ref().map(|c| c.id.clone()).unwrap_or_default();
    if d.kind == WriteKind::Delete {
        let mut of_site = Map::new();
        of_site.insert("site".into(), json!(own));
        let mut parts = Vec::new();
        for (module, one, many) in [
            ("pages", "page", "pages"),
            ("fragments", "component", "components"),
            ("entries", "entry", "entries"),
            ("nav-items", "menu link", "menu links"),
        ] {
            let n = records.all(&d.org, module, &of_site).await?.len();
            parts.extend(count(n, one, many));
        }
        return if parts.is_empty() {
            Ok(())
        } else {
            Err(refuse(format!(
                "Delete what this site holds first: {}.",
                parts.join(", ")
            )))
        };
    }
    let mut e = Errors::new();
    let given: Vec<String> = d
        .values
        .get("domains")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(rules::clean_domain)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut domains: Vec<String> = Vec::new();
    for domain in given {
        if !rules::is_domain(&domain) {
            e.insert(
                "domains".into(),
                format!("“{domain}” is not a domain. Use one like example.com."),
            );
        } else if !domains.contains(&domain) {
            domains.push(domain);
        }
    }
    for other in records.all(&d.org, "sites", &Map::new()).await? {
        if other.id == own {
            continue;
        }
        let theirs: Vec<String> = other
            .values
            .get("domains")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(rules::clean_domain)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(taken) = domains.iter().find(|x| theirs.contains(x)) {
            let name = text(&other.values, "name").unwrap_or_default();
            e.insert(
                "domains".into(),
                format!("{taken} already belongs to the site “{name}”."),
            );
        }
    }
    if !saves(d) {
        // A restore keeps its values: only another site on the same domain stops it.
        return finish(e);
    }
    d.values.insert("domains".into(), json!(domains));
    for (field, message) in rules::collection_paths(&d.values) {
        e.insert(field, message);
    }
    if d.text("jsonLd") != d.was("jsonLd") && !rules::is_json_or_blank(d.text("jsonLd")) {
        e.insert("jsonLd".into(), "This is not valid JSON.".into());
    }
    if let Some(bad) = d
        .values
        .get("blockedPaths")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find(|p| !p.starts_with('/') || p.contains(char::is_whitespace))
    {
        e.insert(
            "blockedPaths".into(),
            format!("“{bad}” is not a path. Start with /, like /thank-you."),
        );
    }
    for (field, message) in languages::check(&mut d.values) {
        e.insert(field, message);
    }
    for (field, message) in consent::problems(&d.values) {
        e.insert(field, message);
    }
    for (field, kind) in [("headerFragment", "header"), ("footerFragment", "footer")] {
        let id = d.text(field).to_owned();
        if id.is_empty() || id == d.was(field) {
            continue;
        }
        let fits = records
            .get(&d.org, "fragments", &id)
            .await?
            .is_some_and(|f| {
                text(&f.values, "site").as_deref() == Some(own.as_str())
                    && text(&f.values, "kind").as_deref() == Some(kind)
            });
        if !fits {
            e.insert(field.into(), format!("Choose a {kind} of this site."));
        }
    }
    finish(e)?;
    if let Some(c) = &d.current {
        // As they are now, so that this change can be taken back.
        let before = store::SiteSettings {
            id: format!("{}:{}:{}", d.org, c.id, c.version),
            org: d.org.clone(),
            site: c.id.clone(),
            version: c.version,
            values: serde_json::to_string(&c.values).unwrap_or_default(),
            saved_by: c.updated_by.clone(),
            saved_at: c.updated_at.clone(),
        };
        store::keep_site_settings(&records.db, &before).await?;
    }
    Ok(())
}

/// Pages and components: what their design and their use allow.
async fn design_record(records: &Records, d: &Draft) -> ApiResult<()> {
    let current = d.current.as_ref();
    if d.module == "fragments"
        && let Some(c) = current
    {
        let moved = d.text("key") != d.was("key") || d.text("site") != d.was("site");
        if d.kind == WriteKind::Delete || (d.kind == WriteKind::Update && moved) {
            let uses = usage::of_site(records, &d.org, d.was("site"))
                .await?
                .remove(&c.id)
                .unwrap_or_default();
            if !uses.is_empty() {
                let at = usage::sentence(&uses);
                return Err(if d.kind == WriteKind::Delete {
                    refuse(format!(
                        "This component is used by {at}. Take it out there first."
                    ))
                } else {
                    one(
                        "key",
                        format!("The key and site cannot change: it is used by {at}."),
                    )
                });
            }
        }
    }
    if !saves(d) {
        return Ok(());
    }
    if d.module == "pages"
        && d.text("path") != d.was("path")
        && let Some(site) = records.get(&d.org, "sites", d.text("site")).await?
    {
        let l = languages::Languages::of(&site.values);
        if let Some(help) = languages::taken_by(&l, d.text("path")) {
            return Err(one("path", help));
        }
    }
    if d.module == "pages" && d.text("kind").starts_with("collection-") {
        template(records, d).await?;
    }
    if d.text("jsonLd") != d.was("jsonLd") && !rules::is_json_or_blank(d.text("jsonLd")) {
        return Err(one("jsonLd", "This is not valid JSON."));
    }
    if d.text("status") == "published" && d.was("status") != "published" {
        let live = match current {
            Some(c) => store::is_live(&records.db, &d.org, &d.module, &c.id).await?,
            None => false,
        };
        if !live {
            return Err(one(
                "status",
                "Design it first, then publish it from its design screen.",
            ));
        }
    }
    Ok(())
}

/// A collection's list or item page: it names its collection, and a site has one of each.
async fn template(records: &Records, d: &Draft) -> ApiResult<()> {
    if d.text("collection").is_empty() {
        return Err(one("collection", "Choose the collection it shows."));
    }
    let mut same = Map::new();
    for key in ["site", "kind", "collection"] {
        same.insert(key.into(), json!(d.text(key)));
    }
    let own = d.current.as_ref().map(|c| c.id.as_str());
    let others = records.all(&d.org, "pages", &same).await?;
    if others.iter().any(|p| Some(p.id.as_str()) != own) {
        let taken = "This site already has this page of the collection. Change that one.";
        return Err(one("collection", taken));
    }
    Ok(())
}

/// The lines of hiding and showing a record keeps.
const VISIBILITY_LINES: usize = 40;

/// Taking off what was public needs a reason, and putting it back clears it. Each is a line in the record's own
/// `visibilityLog`, which nobody writes by hand.
fn visibility(d: &mut Draft, now: i64) -> ApiResult<()> {
    if !saves(d) {
        return Ok(());
    }
    let kept = d.was("visibilityLog").to_owned();
    d.values.insert("visibilityLog".into(), json!(kept));
    if d.kind != WriteKind::Update {
        return Ok(());
    }
    let (was, next) = (d.was("status"), d.text("status"));
    let hiding = was == "published" && !next.is_empty() && next != "published";
    let showing = was != "published" && next == "published" && !d.was("hiddenReason").is_empty();
    if !hiding && !showing {
        return Ok(());
    }
    let when: String = rules::rfc3339(now).chars().take(16).collect();
    let reason = d.text("hiddenReason").trim().to_owned();
    let (line, reason) = if hiding {
        if reason.is_empty() {
            return Err(one("hiddenReason", "Say why it is hidden."));
        }
        (format!("{when} {} hid it: {reason}", d.actor), reason)
    } else {
        (format!("{when} {} showed it again", d.actor), String::new())
    };
    let mut lines: Vec<&str> = kept.lines().collect();
    lines.push(&line);
    let from = lines.len().saturating_sub(VISIBILITY_LINES);
    d.values
        .insert("visibilityLog".into(), json!(lines[from..].join("\n")));
    d.values.insert("hiddenReason".into(), json!(reason));
    Ok(())
}

/// A blog post, entry, press release or solution.
fn content(d: &mut Draft, now: i64) -> ApiResult<()> {
    if !saves(d) {
        return Ok(());
    }
    let mut e = Errors::new();
    if d.text("slug").trim().is_empty() {
        let slug = if d.was("slug").is_empty() {
            rules::slugify(d.text("title"))
        } else {
            d.was("slug").to_owned()
        };
        if slug.is_empty() && !d.text("title").trim().is_empty() {
            e.insert(
                "slug".into(),
                "Write a web address with letters a to z or digits.".into(),
            );
        }
        d.values.insert("slug".into(), json!(slug));
    }
    if d.text("body") != d.was("body") && rules::is_active_html(d.text("body")) {
        e.insert(
            "body".into(),
            "Scripts, frames and event handlers are not allowed in the text.".into(),
        );
    }
    match d.text("status") {
        "scheduled" => {
            let at = rules::instant(d.text("publishAt"));
            let asked = d.was("status") != "scheduled" || d.text("publishAt") != d.was("publishAt");
            match at {
                None => {
                    e.insert("publishAt".into(), "Choose when it goes live.".into());
                }
                Some(at) if at <= now && asked => {
                    e.insert("publishAt".into(), "Choose a time in the future.".into());
                }
                Some(at) => {
                    let day: String = rules::rfc3339(at).chars().take(10).collect();
                    d.values.insert("publishDate".into(), json!(day));
                }
            }
        }
        "published"
            if !matches!(d.module.as_str(), "solutions" | "products")
                && d.text("publishDate").is_empty() =>
        {
            let day: String = rules::rfc3339(now).chars().take(10).collect();
            d.values.insert("publishDate".into(), json!(day));
        }
        _ => {}
    }
    finish(e)
}

/// An offer's button goes somewhere, and it ends after it starts. A top strip or page banner has the rules of its own.
async fn offer(records: &Records, d: &mut Draft) -> ApiResult<()> {
    if !saves(d) {
        return Ok(());
    }
    let was = d
        .current
        .as_ref()
        .map_or("offer", |c| banners::kind_of(&c.values));
    if banners::kind_of(&d.values) != "offer" || was != "offer" {
        return banners::check(records, d).await;
    }
    let mut e = Errors::new();
    let to = d.text("buttonUrl").trim();
    if !to.is_empty() && !rules::is_nav_url(to) {
        let help = "Use a page of the site like /pricing, or a full web address.";
        e.insert("buttonUrl".into(), help.into());
    }
    let at = |key: &str| rules::instant(d.text(key));
    if let (Some(from), Some(to)) = (at("startsAt"), at("endsAt"))
        && to <= from
    {
        e.insert("endsAt".into(), "Choose an end after the start.".into());
    }
    finish(e)
}

/// An uploaded video is played from its own address; without one there is a link to a video.
fn video(d: &mut Draft) -> ApiResult<()> {
    if !saves(d) {
        return Ok(());
    }
    let file = d.values.get("file").unwrap_or(&Value::Null);
    if let Some(address) = films::address(&d.org, file) {
        d.values.insert("url".into(), json!(address));
    } else if d.text("url").starts_with(&films::home(&d.org)) {
        return Err(one(
            "url",
            "The file was taken away. Upload another one, or give a link.",
        ));
    } else if live::player(d.text("url")).is_none() {
        let help = "Upload a file, or use a YouTube or Vimeo address or an https link to an MP4 or WebM file.";
        return Err(one("url", help));
    }
    Ok(())
}

async fn submission(records: &Records, d: &mut Draft) -> ApiResult<()> {
    if !saves(d) {
        return Ok(());
    }
    let who = d.text("assignee").trim().to_lowercase();
    if who.is_empty() || who == d.was("assignee") {
        return Ok(());
    }
    let who = colleague(records, &d.org, &who).await?;
    d.values.insert("assignee".into(), json!(who));
    Ok(())
}

/// The colleague a submission is given to, their address in one form; someone who cannot open Website is refused.
pub async fn colleague(records: &Records, org: &str, email: &str) -> ApiResult<String> {
    let who = email.trim().to_lowercase();
    if !records.staff().is_staff(org, &who).await? {
        return Err(one("assignee", "Choose a colleague who can open Website."));
    }
    Ok(who)
}

/// The email in one form, and when someone opted out.
fn subscriber(d: &mut Draft) {
    if !saves(d) {
        return;
    }
    let email = d.text("email").trim().to_lowercase();
    d.values.insert("email".into(), json!(email));
    let out = d.text("status") == "unsubscribed";
    if !out {
        d.values.insert("unsubscribedAt".into(), Value::Null);
    } else if d.was("status") != "unsubscribed" || d.text("unsubscribedAt").is_empty() {
        d.values
            .insert("unsubscribedAt".into(), json!(rules::now_rfc3339()));
    }
}
