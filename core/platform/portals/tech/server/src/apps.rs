//! The apps an organization has in stores: one row for each app and platform, its builds, and what went to the store.
//! Tech writes down and checks; people (or their own deploys) do the sending, because no portal holds store keys that
//! Tech could use. Only one production release of an app is on its way at a time: an index in the database says so.

use crate::clock::{format, text, today};
use crate::monitors::{self, whole};
use crate::preflight::{self, Facts, is_version};
use crate::routes::{can_manage, clash, every, field_error, manager, member};
use crate::{errors, installs, keys, trail};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::{IndexOptions, ReturnDocument};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const APPS: &str = "tech_apps";
pub const BUILDS: &str = "tech_app_builds";
pub const RELEASES: &str = "tech_app_releases";
const PLATFORMS: [&str; 3] = ["android", "ios", "desktop"];
const MOST: u64 = 30;
/// States of a release that is not over yet.
const OPEN: [&str; 3] = ["submitted", "rolling-out", "halted"];
const NOTES_MAX: usize = 4000;

fn table(records: &Records, name: &str) -> Collection<Document> {
    records.db.collection(name)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let unique = |keys: Document, only: Option<Document>| {
        let mut options = IndexOptions::builder().unique(true).build();
        options.partial_filter_expression = only;
        IndexModel::builder().keys(keys).options(options).build()
    };
    let app = doc! { "orgId": 1, "platform": 1, "identifier": 1 };
    let build = doc! { "orgId": 1, "app": 1, "number": -1 };
    let open = doc! { "lock": { "$type": "string" } };
    let newest = doc! { "orgId": 1, "app": 1, "at": -1 };
    for (name, index) in [
        (APPS, unique(app, None)),
        (BUILDS, unique(build, None)),
        (RELEASES, unique(doc! { "lock": 1 }, Some(open))),
        (RELEASES, IndexModel::builder().keys(newest).build()),
    ] {
        db.collection::<Document>(name).create_index(index).await?;
    }
    Ok(())
}

/// The answer when the database refused a second one of something.
fn once(second: ApiError) -> impl FnOnce(mongodb::error::Error) -> ApiError {
    move |e| {
        if e.to_string().contains("E11000") {
            second
        } else {
            e.into()
        }
    }
}

// ---- What people type ----

fn trimmed(s: Option<&String>) -> &str {
    s.map(|s| s.trim()).unwrap_or_default()
}

/// A text of at most `max` characters.
fn short(key: &str, text: &str, max: usize) -> ApiResult<()> {
    if text.chars().count() <= max {
        Ok(())
    } else {
        Err(field_error(key, format!("Use at most {max} characters.")))
    }
}

/// An address of a web page that may be shown as a link.
fn check_url(key: &str, url: &str) -> ApiResult<()> {
    short(key, url, 500)?;
    if url.is_empty() || (url.starts_with("https://") && !url.contains(char::is_whitespace)) {
        return Ok(());
    }
    Err(field_error(
        key,
        "Use an address that starts with https://.",
    ))
}

fn check_version(key: &str, version: &str) -> ApiResult<()> {
    if is_version(version) {
        Ok(())
    } else {
        Err(field_error(key, "Use a version such as 1.4.0."))
    }
}

fn one_of(key: &str, value: &str, all: &[&str]) -> ApiResult<()> {
    if all.contains(&value) {
        Ok(())
    } else {
        Err(field_error(
            key,
            format!("Choose one of: {}.", all.join(", ")),
        ))
    }
}

// ---- Apps ----

pub struct App {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub identifier: String,
    pub store_url: Option<String>,
    /// Older versions are told that they must update.
    pub minimum: Option<String>,
    pub notice: String,
    /// What Tech knows of the app in its store (`appstores.rs`).
    pub store: Document,
}

impl App {
    fn of(d: &Document) -> Self {
        let word = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let some = |k: &str| Some(word(k)).filter(|w| !w.is_empty());
        Self {
            id: word("_id"),
            name: word("name"),
            platform: word("platform"),
            identifier: word("identifier"),
            store_url: some("storeUrl"),
            minimum: some("minimumVersion"),
            notice: word("notice"),
            store: d.get_document("store").cloned().unwrap_or_default(),
        }
    }

    /// What an old version tells its person.
    pub fn words(&self) -> String {
        if self.notice.is_empty() {
            format!("A new version of {} is ready. Please update.", self.name)
        } else {
            self.notice.clone()
        }
    }

    fn shown(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "platform": self.platform, "identifier": self.identifier, "storeUrl": self.store_url,
            "minimumVersion": self.minimum, "notice": self.notice })
    }

    pub fn thing(&self) -> String {
        format!("app:{}", self.id)
    }

    /// Says something about this app in its history and to the other portals.
    async fn tell(
        &self,
        records: &Records,
        org: &str,
        kind: &str,
        what: &str,
        mut v: Value,
        by: &str,
    ) -> ApiResult<()> {
        trail::note(records, org, &self.thing(), what, by).await?;
        v["app"] = json!(self.name);
        v["platform"] = json!(self.platform);
        let title = format!("{} {what}", self.name);
        monitors::publish(records, org, kind, &title, v.clone(), by).await?;
        crate::builds::about_app(records, org, kind, &title, &v, by).await;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppInput {
    name: String,
    platform: String,
    identifier: String,
    #[serde(default)]
    store_url: Option<String>,
    #[serde(default)]
    minimum_version: Option<String>,
    #[serde(default)]
    notice: Option<String>,
}

impl AppInput {
    fn checked(&self) -> ApiResult<Document> {
        let (name, identifier) = (self.name.trim(), self.identifier.trim());
        if name.is_empty() {
            return Err(field_error("name", "Give the app a name."));
        }
        short("name", name, 80)?;
        one_of("platform", &self.platform, &PLATFORMS)?;
        let fits = |c: char| c.is_ascii_alphanumeric() || ".-_".contains(c);
        if !(3..=150).contains(&identifier.len()) || !identifier.chars().all(fits) {
            return Err(field_error(
                "identifier",
                "Use the app's name in its store, such as com.example.shop.",
            ));
        }
        let url = trimmed(self.store_url.as_ref());
        check_url("storeUrl", url)?;
        let minimum = trimmed(self.minimum_version.as_ref());
        if !minimum.is_empty() {
            check_version("minimumVersion", minimum)?;
        }
        let notice = trimmed(self.notice.as_ref());
        short("notice", notice, 300)?;
        Ok(
            doc! { "name": name, "platform": &self.platform, "identifier": identifier, "storeUrl": url, "minimumVersion": minimum, "notice": notice },
        )
    }
}

pub async fn app(records: &Records, org: &str, id: &str) -> ApiResult<App> {
    let which = doc! { "_id": id, "orgId": org };
    let d = table(records, APPS).find_one(which).await?;
    let d = d.ok_or_else(|| ApiError::not_found("This app is gone."))?;
    Ok(App::of(&d))
}

/// The app a device or a deploy means.
pub async fn named(
    records: &Records,
    org: &str,
    platform: &str,
    identifier: &str,
) -> ApiResult<Option<App>> {
    let which = doc! { "orgId": org, "platform": platform, "identifier": identifier };
    let d = table(records, APPS).find_one(which).await?;
    Ok(d.as_ref().map(App::of))
}

/// The production version people get from the store now.
pub async fn live_version(records: &Records, org: &str, app: &str) -> ApiResult<Option<String>> {
    let which = doc! { "orgId": org, "app": app, "track": "production", "state": "live" };
    let newest = table(records, RELEASES)
        .find_one(which)
        .sort(doc! { "number": -1 })
        .await?;
    Ok(newest.and_then(|d| d.get_str("version").ok().map(str::to_owned)))
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = table(records, APPS)
        .find(doc! { "orgId": org })
        .sort(doc! { "name": 1, "platform": 1 })
        .await?
        .try_collect()
        .await?;
    let mut items = Vec::new();
    for d in &rows {
        let app = App::of(d);
        let now = installs::summary(records, org, &app).await?;
        let lock = doc! { "orgId": org, "lock": &app.id };
        let running = table(records, RELEASES).find_one(lock).await?;
        let mut v = app.shown();
        for key in ["latest", "devices", "outdated"] {
            v[key] = now[key].clone();
        }
        v["running"] = json!(running.as_ref().map(release_shown));
        items.push(v);
    }
    Ok(json!({ "items": items }))
}

pub async fn save_app(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &AppInput,
    by: &str,
) -> ApiResult<Value> {
    let mut row = input.checked()?;
    let taken = || field_error("identifier", "This app is in the list already.");
    let apps = table(records, APPS);
    let (id, what) = if let Some(id) = id {
        app(records, org, id).await?;
        let which = doc! { "_id": id, "orgId": org };
        let change = apps.update_one(which, doc! { "$set": row });
        change.await.map_err(once(taken()))?;
        (id.to_owned(), "Changed")
    } else {
        if apps.count_documents(doc! { "orgId": org }).await? >= MOST {
            return Err(field_error("name", format!("Keep at most {MOST} apps.")));
        }
        let id = token(12);
        row.extend(doc! { "_id": &id, "orgId": org, "by": by, "at": DateTime::now() });
        apps.insert_one(row).await.map_err(once(taken()))?;
        (id, "Added")
    };
    let app = app(records, org, &id).await?;
    trail::note(records, org, &app.thing(), what, by).await?;
    Ok(json!({ "app": app.shown() }))
}

/// Takes an app off the list with its builds, releases and devices.
pub async fn remove_app(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<()> {
    let gone = app(records, org, id).await?;
    for name in [BUILDS, RELEASES, installs::INSTALLS]
        .into_iter()
        .chain(crate::appstores::TABLES)
    {
        let of = doc! { "orgId": org, "app": id };
        table(records, name).delete_many(of).await?;
    }
    let one = doc! { "_id": id, "orgId": org };
    table(records, APPS).delete_one(one).await?;
    let what = format!("{} was removed", gone.name);
    trail::note(records, org, &gone.thing(), &what, by).await
}

// ---- Builds ----

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BuildInput {
    pub version: String,
    pub number: i64,
    /// staging, or production when left out.
    pub environment: Option<String>,
    /// failed, or built when left out.
    pub status: Option<String>,
    pub identifier: Option<String>,
    pub commit: Option<String>,
    pub url: Option<String>,
    pub signing_expires: Option<String>,
    pub notes: Option<String>,
}

impl BuildInput {
    fn checked(&self) -> ApiResult<Document> {
        let version = self.version.trim();
        check_version("version", version)?;
        if !(1..=2_100_000_000).contains(&self.number) {
            return Err(field_error("number", "Use a whole number from 1."));
        }
        let environment = self.environment.as_deref().unwrap_or("production");
        one_of("environment", environment, &["staging", "production"])?;
        let status = self.status.as_deref().unwrap_or("built");
        one_of("status", status, &["built", "failed"])?;
        let url = trimmed(self.url.as_ref());
        check_url("url", url)?;
        let expires = trimmed(self.signing_expires.as_ref());
        if !expires.is_empty() && !is_date(expires) {
            return Err(field_error("signingExpires", "Use a date like 2026-12-31."));
        }
        let identifier = trimmed(self.identifier.as_ref());
        let commit = trimmed(self.commit.as_ref());
        let notes = trimmed(self.notes.as_ref());
        short("identifier", identifier, 150)?;
        short("commit", commit, 80)?;
        short("notes", notes, NOTES_MAX)?;
        Ok(
            doc! { "version": version, "number": self.number, "environment": environment, "status": status, "identifier": identifier,
            "commit": commit, "url": url, "signingExpires": expires, "notes": notes },
        )
    }
}

fn build_shown(d: &Document) -> Value {
    let word = |k: &str| d.get_str(k).ok().filter(|w| !w.is_empty());
    json!({ "id": word("_id"), "version": word("version"), "number": whole(d, "number"), "environment": word("environment"), "status": word("status"),
        "identifier": word("identifier"), "commit": word("commit"), "url": word("url"), "signingExpires": word("signingExpires"),
        "notes": word("notes"), "by": word("by"), "at": format(whole(d, "at")) })
}

pub async fn add_build(
    records: &Records,
    org: &str,
    id: &str,
    input: &BuildInput,
    by: &str,
) -> ApiResult<Value> {
    let app = app(records, org, id).await?;
    let mut row = input.checked()?;
    row.extend(doc! { "_id": token(12), "orgId": org, "app": id, "by": by, "at": DateTime::now() });
    let taken = field_error("number", "There is a build with this number already.");
    let made = table(records, BUILDS).insert_one(&row).await;
    made.map_err(once(taken))?;
    let v = build_shown(&row);
    let mut what = format!("Build {} ({})", input.number, input.version.trim());
    if v["status"] == "failed" {
        what += " failed";
    }
    app.tell(records, org, "app-builds", &what, v.clone(), by)
        .await?;
    Ok(json!({ "build": v }))
}

// ---- Releases ----

fn release_shown(d: &Document) -> Value {
    let word = |k: &str| d.get_str(k).unwrap_or_default();
    json!({ "id": word("_id"), "version": word("version"), "number": whole(d, "number"), "track": word("track"), "state": word("state"),
        "percent": whole(d, "percent"), "notes": word("notes"), "why": word("why"), "by": word("by"), "at": format(whole(d, "at")),
        "changedAt": format(whole(d, "changedAt")) })
}

async fn rows_of(records: &Records, org: &str, app: &str, name: &str) -> ApiResult<Vec<Document>> {
    let rows = table(records, name)
        .find(doc! { "orgId": org, "app": app })
        .sort(doc! { "at": -1 })
        .limit(100)
        .await?;
    Ok(rows.try_collect().await?)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub build: String,
    /// testing or production.
    pub track: String,
    #[serde(default)]
    pub notes: Option<String>,
    /// The warnings were read.
    #[serde(default)]
    pub accept: bool,
    /// The version typed again, for a production release.
    #[serde(default)]
    pub confirm: Option<String>,
}

/// The checks of a build before it goes to testers or to everyone.
pub async fn check(records: &Records, org: &str, id: &str, plan: &Plan) -> ApiResult<Value> {
    let (checks, _, _) = checked(records, org, id, plan).await?;
    Ok(json!({ "verdict": preflight::verdict(&checks), "checks": checks }))
}

async fn checked(
    records: &Records,
    org: &str,
    id: &str,
    plan: &Plan,
) -> ApiResult<(Vec<Value>, Document, String)> {
    one_of("track", &plan.track, &["testing", "production"])?;
    let app = app(records, org, id).await?;
    let which = doc! { "_id": &plan.build, "orgId": org, "app": id };
    let b = table(records, BUILDS).find_one(which).await?;
    let b = b.ok_or_else(|| field_error("build", "Choose one of the builds."))?;
    let word = |k: &str| b.get_str(k).unwrap_or_default().to_owned();
    let typed = trimmed(plan.notes.as_ref());
    short("notes", typed, NOTES_MAX)?;
    let notes = if typed.is_empty() {
        word("notes")
    } else {
        typed.to_owned()
    };
    let out = rows_of(records, org, id, RELEASES).await?;
    let is = |d: &Document, k: &str, v: &str| d.get_str(k) == Ok(v);
    let version = word("version");
    let sent = out
        .iter()
        .filter(|d| is(d, "track", &plan.track) && !is(d, "state", "cancelled"));
    let running = out.iter().find(|d| d.get_str("lock").is_ok());
    let groups = every(records, org, errors::GROUPS).await?;
    let began = groups.iter().filter(|e| {
        let first = text(&e.values, "firstRelease").unwrap_or_default();
        text(&e.values, "status").as_deref() == Some("open")
            && is_version(first.trim_start_matches('v'))
            && preflight::numbers(&first) == preflight::numbers(&version)
    });
    let facts = Facts {
        production: plan.track == "production",
        built: word("status") == "built",
        for_production: word("environment") == "production",
        app_identifier: app.identifier,
        build_identifier: word("identifier"),
        number: whole(&b, "number"),
        last_number: sent.map(|d| whole(d, "number")).max(),
        live_version: live_version(records, org, id).await?,
        signing_expires: Some(word("signingExpires")).filter(|d| !d.is_empty()),
        today: today(),
        has_file: !word("url").is_empty(),
        has_notes: !notes.is_empty(),
        tested: out
            .iter()
            .any(|d| is(d, "track", "testing") && is(d, "version", &version)),
        open_errors: began.count(),
        running: running.map(|d| d.get_str("version").unwrap_or_default().to_owned()),
        version,
    };
    Ok((preflight::checks(&facts), b, notes))
}

/// Writes down that a build went to the store. Every check is made again here.
pub async fn release(
    records: &Records,
    org: &str,
    id: &str,
    plan: &Plan,
    by: &str,
) -> ApiResult<Value> {
    let (checks, b, notes) = checked(records, org, id, plan).await?;
    let version = b.get_str("version").unwrap_or_default();
    let verdict = preflight::verdict(&checks);
    if verdict == "stop" {
        let why = checks.iter().find(|c| c["state"] == "stop");
        let why = why.and_then(|c| c["detail"].as_str()).unwrap_or_default();
        return Err(clash(format!("This release cannot go out. {why}")));
    }
    if verdict == "warn" && !plan.accept {
        return Err(field_error(
            "accept",
            "Read the warnings and accept them first.",
        ));
    }
    let production = plan.track == "production";
    if production && trimmed(plan.confirm.as_ref()) != version {
        return Err(field_error("confirm", format!("Type {version} to go on.")));
    }
    let now = DateTime::now();
    let mut row = doc! {
        "_id": token(12), "orgId": org, "app": id, "build": &plan.build, "version": version, "number": whole(&b, "number"),
        "track": &plan.track, "state": "submitted", "percent": 0_i64, "notes": notes, "why": "", "by": by, "at": now, "changedAt": now,
    };
    if production {
        row.insert("lock", id);
    }
    let second = clash("Another release of this app was started a moment ago.");
    let made = table(records, RELEASES).insert_one(&row).await;
    made.map_err(once(second))?;
    told(records, org, id, &row, by).await?;
    detail(records, org, id).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub state: String,
    /// How many of 100 people get it, while it rolls out.
    #[serde(default)]
    pub percent: Option<i64>,
    /// Why it was rejected, halted or cancelled.
    #[serde(default)]
    pub why: Option<String>,
}

/// Where a release may go from where it is.
fn next(from: &str) -> &'static [&'static str] {
    match from {
        "submitted" => &["rolling-out", "live", "rejected", "cancelled"],
        "rolling-out" => &["rolling-out", "live", "halted"],
        "halted" => &["rolling-out", "cancelled"],
        _ => &[],
    }
}

pub async fn advance(
    records: &Records,
    org: &str,
    id: &str,
    release: &str,
    m: &Move,
    by: &str,
) -> ApiResult<Value> {
    let rows = table(records, RELEASES);
    let which = doc! { "_id": release, "orgId": org, "app": id };
    let d = rows.find_one(which).await?;
    let d = d.ok_or_else(|| ApiError::not_found("This release is gone."))?;
    let from = d.get_str("state").unwrap_or_default();
    if !next(from).contains(&m.state.as_str()) {
        return Err(clash(format!(
            "A release that is {from} cannot become {}.",
            m.state
        )));
    }
    let percent = match m.state.as_str() {
        "rolling-out" => m.percent.unwrap_or_default(),
        "live" => 100,
        _ => whole(&d, "percent"),
    };
    if m.state == "rolling-out" && !(1..=99).contains(&percent) {
        return Err(field_error("percent", "Use a whole number from 1 to 99."));
    }
    let why = trimmed(m.why.as_ref());
    if ["rejected", "halted", "cancelled"].contains(&m.state.as_str()) && why.is_empty() {
        return Err(field_error("why", "Say why."));
    }
    short("why", why, 500)?;
    let mut set = doc! { "$set": { "state": &m.state, "percent": percent, "why": why, "changedAt": DateTime::now() } };
    if !OPEN.contains(&m.state.as_str()) {
        set.insert("$unset", doc! { "lock": "" });
    }
    // Only from what was read: two people at once do not undo each other.
    let changed = d.get("changedAt").cloned().unwrap_or(Bson::Null);
    let was = doc! { "_id": release, "orgId": org, "state": from, "changedAt": changed };
    let moved = rows
        .find_one_and_update(was, set)
        .return_document(ReturnDocument::After)
        .await?;
    let moved = moved.ok_or_else(|| clash("Somebody moved this release a moment ago."))?;
    told(records, org, id, &moved, by).await?;
    detail(records, org, id).await
}

/// Says in the app's history and to the other portals where a release stands.
async fn told(records: &Records, org: &str, id: &str, d: &Document, by: &str) -> ApiResult<()> {
    let app = app(records, org, id).await?;
    let v = release_shown(d);
    let word = |k: &str| v[k].as_str().unwrap_or_default().replace('-', " ");
    let version = v["version"].as_str().unwrap_or_default();
    let mut what = format!("{version} for {}: {}", word("track"), word("state"));
    if v["state"] == "rolling-out" {
        what += &format!(" to {}%", v["percent"]);
    }
    if let Some(why) = v["why"].as_str().filter(|w| !w.is_empty()) {
        what += &format!(". {why}");
    }
    app.tell(records, org, "app-releases", &what, v, by).await
}

/// One app with everything about it.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let app = app(records, org, id).await?;
    let builds = rows_of(records, org, id, BUILDS).await?;
    let releases = rows_of(records, org, id, RELEASES).await?;
    Ok(json!({
        "app": app.shown(), "installs": installs::summary(records, org, &app).await?,
        "builds": builds.iter().map(build_shown).collect::<Vec<_>>(),
        "releases": releases.iter().map(release_shown).collect::<Vec<_>>(),
        "history": trail::of(records, org, &app.thing()).await?,
    }))
}

// ---- The routes ----

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/apps";
    Router::new()
        .route(t, get(all).post(add))
        .route(
            &format!("{t}/{{id}}"),
            get(one).put(change).delete(drop_app),
        )
        .route(&format!("{t}/{{id}}/builds"), post(new_build))
        .route(&format!("{t}/{{id}}/check"), post(look))
        .route(&format!("{t}/{{id}}/releases"), post(send))
        .route(&format!("{t}/{{id}}/releases/{{release}}"), put(move_it))
}

type Answer = ApiResult<Json<Value>>;
type One = Path<(String, String)>;

async fn all(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = list(&s.records, &org).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

async fn add(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<AppInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = manager(&s, &h, &org).await?.email;
    let made = save_app(&s.records, &org, None, &input, &by).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn one(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = detail(&s.records, &org, &id).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

async fn change(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(input): Json<AppInput>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    let saved = save_app(&s.records, &org, Some(&id), &input, &by).await?;
    Ok(Json(saved))
}

async fn drop_app(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
) -> ApiResult<StatusCode> {
    let by = manager(&s, &h, &org).await?.email;
    remove_app(&s.records, &org, &id, &by).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn new_build(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(input): Json<BuildInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (user, _) = member(&s, &h, &org).await?;
    let made = add_build(&s.records, &org, &id, &input, &user.email).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn look(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(plan): Json<Plan>,
) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(check(&s.records, &org, &id, &plan).await?))
}

/// Testers get a build from any member; everyone else gets one from an owner or an admin.
async fn send(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(plan): Json<Plan>,
) -> Answer {
    let by = if plan.track == "testing" {
        member(&s, &h, &org).await?.0.email
    } else {
        manager(&s, &h, &org).await?.email
    };
    Ok(Json(release(&s.records, &org, &id, &plan, &by).await?))
}

async fn move_it(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, release)): Path<(String, String, String)>,
    Json(m): Json<Move>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    let moved = advance(&s.records, &org, &id, &release, &m, &by).await?;
    Ok(Json(moved))
}

// ---- What a deploy sends ----

#[derive(Debug, Deserialize)]
struct Built {
    platform: String,
    app: String,
    #[serde(flatten)]
    build: Map<String, Value>,
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/tech/v1/builds", post(report))
}

/// `POST /api/tech/v1/builds` (a key for `releases`): a build server says what it built.
async fn report(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(b): Json<Built>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (org, key) = keys::opened(&s, &h, "releases").await?;
    let Some(app) = named(&s.records, &org, &b.platform, b.app.trim()).await? else {
        return Err(field_error("app", "Tech does not know this app yet."));
    };
    let mut build = b.build;
    build
        .entry("identifier")
        .or_insert_with(|| json!(app.identifier));
    let input: BuildInput = serde_json::from_value(Value::Object(build))
        .map_err(|e| field_error("version", format!("This build cannot be read: {e}")))?;
    let by = format!("key:{key}");
    let made = add_build(&s.records, &org, &app.id, &input, &by).await?;
    Ok((StatusCode::CREATED, Json(made)))
}
