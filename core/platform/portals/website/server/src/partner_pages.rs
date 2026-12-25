//! Public pages for partners. The team makes one with one click from what Admin tells of the partner (`known.rs`), and
//! a partner asks for theirs through the Client portal (`ask.rs`). A page is a page of the site like any other
//! (`pages`), built from blocks (`design.rs`), so the design screen opens it. The setup (`setup.rs`) says on which site
//! and below which path they stand, and whether they start as a draft or live.
//!
//! What is written on a page is only what is meant for everyone: Admin's phone number, email, commission and notes of a
//! partner never are, and the lists here leave them out too.

pub mod ask;
mod design;
mod desk;
mod known;
pub mod setup;

pub use desk::{routes, tools};
pub use known::{EVENTS, keep};

use crate::routes::{self, DraftBody, live, merge};
use crate::rules::{self, Errors, text};
use crate::store;
use axum::http::StatusCode;
use design::Words;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const MADE: &str = "_partner_pages";
const PAGES: &str = "pages";
const NO_PAGE: &str = "Page not found";
/// How long one maker of a page keeps others from making it too.
const CLAIM_MS: i64 = 60_000;

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

/// What a partner writes for their own page. All of it is public.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Told {
    pub headline: String,
    pub about: String,
    pub services: Vec<String>,
    pub city: String,
    pub website: String,
    pub email: String,
    pub phone: String,
    pub picture_url: String,
}

impl Told {
    /// Trims everything and checks it, by the names the partner's form uses.
    fn settle(mut self) -> Result<Self, Errors> {
        let mut e = Errors::new();
        for (key, value, max) in [
            ("headline", &mut self.headline, 160),
            ("about", &mut self.about, 4000),
            ("city", &mut self.city, 80),
            ("website", &mut self.website, 500),
            ("email", &mut self.email, 254),
            ("phone", &mut self.phone, 24),
            ("pictureUrl", &mut self.picture_url, 1000),
        ] {
            *value = value.trim().to_owned();
            if value.chars().count() > max {
                e.insert(key.into(), format!("Use {max} characters or fewer"));
            }
        }
        self.services = self
            .services
            .iter()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
            .collect();
        if self.services.len() > 12 || self.services.iter().any(|s| s.chars().count() > 80) {
            let most = "Use at most 12 services, each of 80 characters or fewer";
            e.insert("services".into(), most.into());
        }
        self.phone.retain(|c| !matches!(c, ' ' | '-' | '(' | ')'));
        for (key, value, fits, message) in [
            (
                "website",
                &self.website,
                rules::is_web_link(&self.website),
                "Enter a full web address, like https://example.com",
            ),
            (
                "email",
                &self.email,
                is_email(&self.email),
                "Enter a valid email",
            ),
            (
                "phone",
                &self.phone,
                rules::is_plain_phone(&self.phone),
                "Use digits, with a + in front if you like",
            ),
            (
                "pictureUrl",
                &self.picture_url,
                self.picture_url.starts_with("https://") && rules::is_web_link(&self.picture_url),
                "Use a picture's address that starts with https://",
            ),
        ] {
            if !value.is_empty() && !fits {
                e.entry(key.into()).or_insert(message.into());
            }
        }
        if e.is_empty() { Ok(self) } else { Err(e) }
    }
}

/// Whose page it is, kept beside the page's record.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    #[serde(rename = "_id")]
    id: String,
    org: String,
    /// Admin's id of the partner; blank for someone Admin did not tell about.
    partner: String,
    /// The address the partner signs in to the Client portal with; blank when nobody knows it.
    email: String,
    name: String,
    /// The page's record; blank while it is being made.
    page: String,
    /// The HTML this portal wrote: a draft that is different was changed by the team.
    html: String,
    /// What the partner asked for last; the Client portal's form starts from it.
    told: Told,
    /// Did the partner ask for it?
    asked: bool,
    /// The partner took it down, so the partner may also put it back.
    rested: bool,
    claimed: i64,
}

fn made(records: &Records) -> Collection<Row> {
    records.db.collection(MADE)
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    known::ensure_indexes(db).await?;
    for keys in [doc! { "org": 1, "page": 1 }, doc! { "org": 1, "email": 1 }] {
        let index = IndexModel::builder()
            .keys(keys)
            .options(IndexOptions::default())
            .build();
        db.collection::<Document>(MADE).create_index(index).await?;
    }
    Ok(())
}

async fn rows(records: &Records, org: &str) -> ApiResult<Vec<Row>> {
    let found = made(records).find(doc! { "org": org }).await?;
    Ok(found.try_collect().await?)
}

/// The page a row names, while it is there.
async fn page_of(records: &Records, row: &Row) -> ApiResult<Option<RecordView>> {
    if row.page.is_empty() {
        return Ok(None);
    }
    let found = records.get(&row.org, PAGES, &row.page).await?;
    Ok(found.filter(|p| p.deleted_at.is_none()))
}

/// `draft`, `published` or `hidden` (it was public before).
fn standing(page: &RecordView) -> &'static str {
    match text(&page.values, "status").as_deref() {
        Some("published") => "published",
        _ if page
            .values
            .get("publishedVersion")
            .is_some_and(Value::is_number) =>
        {
            "hidden"
        }
        _ => "draft",
    }
}

/// Where anyone can open a page: on the site's own domain, or on this portal while it has none.
fn address(org: &str, site: &RecordView, path: &str) -> String {
    crate::seo::origin(site).map_or_else(
        || {
            let key = text(&site.values, "key").unwrap_or_default();
            let home = portal_engine::config::portal_url("website");
            format!("{home}/api/public/o/{org}/sites/{key}/html?path={path}")
        },
        |home| format!("{home}{path}"),
    )
}

/// The first free address of a name below the setup's path.
async fn free_path(
    records: &Records,
    org: &str,
    site: &str,
    base: &str,
    name: &str,
) -> ApiResult<String> {
    let mut of_site = Map::new();
    of_site.insert("site".into(), json!(site));
    let taken: HashSet<String> = records
        .all(org, PAGES, &of_site)
        .await?
        .iter()
        .filter_map(|p| text(&p.values, "path"))
        .collect();
    let mut slug = rules::slugify(name);
    if slug.is_empty() {
        slug = "partner".into();
    }
    let base = base.trim_end_matches('/');
    let first = format!("{base}/{slug}");
    let more = (2..).map(|n| format!("{base}/{slug}-{n}"));
    Ok(std::iter::once(first.clone())
        .chain(more)
        .find(|p| !taken.contains(p))
        .unwrap_or(first))
}

/// What search engines and shared links say of a page.
fn head(words: &Words) -> Map<String, Value> {
    let said = words.summary();
    let short: String = if said.chars().count() > 160 {
        said.chars()
            .take(157)
            .collect::<String>()
            .trim_end()
            .to_owned()
            + "..."
    } else {
        said
    };
    let picture = Some(&words.told.picture_url).filter(|u| !u.is_empty());
    let mut out = Map::new();
    out.insert("title".into(), json!(words.name));
    out.insert("metaDescription".into(), json!(short));
    out.insert("ogImageUrl".into(), json!(picture));
    out
}

/// Takes the right to make the page of `row`, or says that someone else is at it.
async fn claim(records: &Records, row: &Row) -> ApiResult<()> {
    let now = rules::now_millis();
    let free = doc! { "_id": &row.id, "page": "", "claimed": { "$lt": now - CLAIM_MS } };
    let set = doc! { "$set": { "claimed": now } };
    if made(records).update_one(free, set).await?.matched_count == 1 {
        return Ok(());
    }
    let new = Row {
        claimed: now,
        ..row.clone()
    };
    match made(records).insert_one(&new).await {
        Err(e) if e.to_string().contains("E11000") => Err(ApiError::new(
            StatusCode::CONFLICT,
            "This page is being made already. Look again in a moment.",
        )),
        done => Ok(done.map(|_| ())?),
    }
}

/// Makes the page of `row` for the first time, or again after it was deleted.
async fn create(
    records: &Records,
    mut row: Row,
    words: &Words,
    on_air: bool,
    by: &str,
) -> ApiResult<Row> {
    let org = row.org.clone();
    let s = setup::load(records, &org).await?;
    let site = s.home(records, &org).await?;
    if !row.page.is_empty() {
        // The page it had is gone. Only the first of two clicks gets past this.
        let gone = doc! { "_id": &row.id, "page": &row.page };
        let empty = doc! { "$set": { "page": "", "claimed": 0_i64 } };
        made(records).update_one(gone, empty).await?;
        row.page.clear();
    }
    claim(records, &row).await?;
    let done = async {
        let path = free_path(records, &org, &site.id, &s.path, &words.name).await?;
        let mut values = head(words);
        values.extend(
            json!({ "site": site.id, "path": path, "kind": "page", "status": "draft", "showHeader": true, "showFooter": true })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        let page = records
            .create(&org, PAGES, &values, None, &Actor::person(by))
            .await?;
        row.page.clone_from(&page.id);
        write(records, &mut row, words, on_air, by).await
    }
    .await;
    if let Err(e) = done {
        // Half a page helps nobody.
        if !row.page.is_empty() {
            let who = Actor::person(by);
            records
                .set_deleted(&org, PAGES, &row.page, true, None, &who)
                .await?;
        }
        made(records)
            .update_one(
                doc! { "_id": &row.id },
                doc! { "$set": { "page": "", "claimed": 0_i64 } },
            )
            .await?;
        return Err(e);
    }
    Ok(row)
}

/// Writes the words into the page's draft, puts it live when `on_air`, and keeps the row.
async fn write(
    records: &Records,
    row: &mut Row,
    words: &Words,
    on_air: bool,
    by: &str,
) -> ApiResult<()> {
    let org = row.org.clone();
    let before = store::load_or_new(&records.db, &org, PAGES, &row.page).await?;
    let (blocks, html) = words.design();
    let body = DraftBody {
        blocks,
        html: html.clone(),
        css: before.draft.css.clone(),
        js: None,
        base_updated_at: Some(before.updated_at).filter(|t| !t.is_empty()),
    };
    // As someone who may not write scripts: whatever a partner typed, none gets through.
    routes::keep_draft(records, &org, PAGES, &row.page, body, false, by).await?;
    if on_air {
        routes::publish_design(records, &org, PAGES, &row.page, by).await?;
    }
    row.html = html;
    row.rested = false;
    made(records)
        .replace_one(doc! { "_id": &row.id }, &*row)
        .await?;
    Ok(())
}

/// The team's one click: the page of a partner Admin told about, as the setup says.
pub async fn from_known(records: &Records, org: &str, partner: &str, by: &str) -> ApiResult<Value> {
    let p = known::one(records, org, partner)
        .await?
        .ok_or_else(|| ApiError::not_found("This partner is not known here."))?;
    let s = setup::load(records, org).await?;
    let row = match find(records, org, &p.key(), &p.email).await? {
        Some(row) if page_of(records, &row).await?.is_some() => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "This partner has a page already.",
            ));
        }
        Some(row) => row,
        None => Row {
            id: format!("{org}:{}", p.key()),
            org: org.to_owned(),
            ..Row::default()
        },
    };
    let row = Row {
        partner: p.id.clone(),
        email: p.email.clone(),
        name: p.name.clone(),
        ..row
    };
    let words = Words::of(records, org, &row, Some(&p)).await?;
    let row = create(records, row, &words, s.start == "published", by).await?;
    let page = live(records, org, PAGES, &row.page, NO_PAGE).await?;
    let site = text(&page.values, "site").unwrap_or_default();
    let site = live(records, org, "sites", &site, "Site not found").await?;
    Ok(describe(org, &page, Some(&site), false))
}

/// The row of a partner: by the key, else by the address they sign in with.
async fn find(records: &Records, org: &str, key: &str, email: &str) -> ApiResult<Option<Row>> {
    let of_key = doc! { "_id": format!("{org}:{key}") };
    if let Some(row) = made(records).find_one(of_key).await? {
        return Ok(Some(row));
    }
    if email.is_empty() {
        return Ok(None);
    }
    let of_email = doc! { "org": org, "email": email };
    Ok(made(records).find_one(of_email).await?)
}

/// One page as the list and the Client portal show it. `changes` says that the draft is newer than what is live.
fn describe(org: &str, page: &RecordView, site: Option<&RecordView>, changes: bool) -> Value {
    let path = text(&page.values, "path").unwrap_or_default();
    json!({
        "page": page.id, "title": text(&page.values, "title"), "path": path, "status": standing(page),
        "url": site.map(|s| address(org, s, &path)), "changes": changes, "updatedAt": page.updated_at,
    })
}

/// Takes a page off the site for a reason; its draft stays.
async fn hide(records: &Records, org: &str, page: &str, why: &str, by: &str) -> ApiResult<()> {
    let mut set = Map::new();
    set.insert("hiddenReason".into(), json!(why));
    merge(records, org, PAGES, page, set, by).await?;
    routes::unpublish_design(records, org, PAGES, page, by).await?;
    Ok(())
}

async fn delete(records: &Records, org: &str, page: &str, by: &str) -> ApiResult<()> {
    let who = Actor::person(by);
    match records
        .set_deleted(org, PAGES, page, true, None, &who)
        .await?
    {
        Outcome::NotFound => Err(ApiError::not_found(NO_PAGE)),
        _ => Ok(()),
    }
}
