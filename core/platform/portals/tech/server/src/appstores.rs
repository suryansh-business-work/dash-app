//! The apps in the stores, as the stores themselves say: one table of every app with its version, what the store says,
//! when it was last sent and what stops the next release; a checklist per app that reads the store and names the exact
//! fix of each item; the countries it is sold in. Tech holds no store key: it asks Integrations (`appstore.*` through
//! App Store Connect, `googleplay.*` through Google Play) with `connect::LINE`. What a store said is kept for
//! [`FRESH_MS`] in `tech_store_reads`, so the table opens at once; Refresh asks again.

use crate::apps::{self, App};
use crate::clock::format;
use crate::connect;
use crate::monitors::whole;
use crate::routes::{can_manage, clash, field_error, manager, member};
use crate::{storework, trail};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

pub const READS: &str = "tech_store_reads";
/// Every table that keeps something of an app in its store; an app that is removed leaves none of it.
pub const TABLES: [&str; 3] = [READS, storework::LISTINGS, storework::REVIEWS];
/// A reading of the store this young is shown without asking again.
pub const FRESH_MS: i64 = 15 * 60 * 1000;
const CONTACT: [&str; 4] = [
    "contactFirstName",
    "contactLastName",
    "contactEmail",
    "contactPhone",
];

pub fn table(records: &Records, name: &str) -> Collection<Document> {
    records.db.collection(name)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    for name in TABLES {
        let by_app = IndexModel::builder()
            .keys(doc! { "orgId": 1, "app": 1 })
            .build();
        db.collection::<Document>(name).create_index(by_app).await?;
    }
    Ok(())
}

/// The store of a platform: its words, and the family of work Integrations does there.
pub fn store_of(platform: &str) -> Option<(&'static str, &'static str)> {
    match platform {
        "ios" => Some(("App Store", "appstore")),
        "android" => Some(("Google Play", "googleplay")),
        _ => None,
    }
}

/// The arguments that name an app to its store.
pub fn named(app: &App) -> Value {
    if app.platform == "ios" {
        json!({ "bundleId": app.identifier })
    } else {
        json!({ "package": app.identifier })
    }
}

/// Asks Integrations for one kind of work on an app (`readiness`, `listing-save` …).
pub async fn ask(
    records: &Records,
    org: &str,
    app: &App,
    what: &str,
    mut args: Value,
    by: &str,
) -> ApiResult<Value> {
    let (_, family) =
        store_of(&app.platform).ok_or_else(|| clash("A desktop app is in no store."))?;
    for (k, v) in named(app).as_object().into_iter().flatten() {
        args[k] = v.clone();
    }
    Ok(connect::LINE
        .ask(records, org, &format!("{family}.{what}"), "", args, by)
        .await?)
}

// ---- Settings of an app in its store ----

fn word<'a>(d: &'a Document, k: &str) -> &'a str {
    d.get_str(k).unwrap_or_default()
}

/// The settings as the pages and tools show them.
pub fn settings_shown(app: &App) -> Value {
    let s = &app.store;
    let list = |k: &str| -> Vec<String> {
        s.get_array(k)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let or = |k: &str, d: &str| {
        Some(word(s, k))
            .filter(|w| !w.is_empty())
            .unwrap_or(d)
            .to_owned()
    };
    let mut v = json!({ "countries": or("countries", "all"), "territories": list("territories"),
        "distribution": or("distribution", "public"), "repo": word(s, "repo"), "path": or("path", "fastlane"),
        "ref": or("ref", "main") });
    for k in CONTACT {
        v[k] = json!(word(s, k));
    }
    v
}

#[derive(schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreInput {
    /// `all`: every country the store has; `only`: the territories named.
    pub countries: String,
    pub territories: Vec<String>,
    /// `public`, or `custom` for an App Store app made for named organizations only.
    pub distribution: String,
    /// Where the listing files are kept: `owner/repository` or a repository of the code connection's owner.
    pub repo: String,
    pub path: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub contact_first_name: String,
    pub contact_last_name: String,
    pub contact_email: String,
    pub contact_phone: String,
}

/// A plain name of a repository, folder or branch.
pub fn plain(s: &str, slashes: bool) -> bool {
    s.len() <= 200
        && s.split('/').all(|p| {
            !p.is_empty()
                && p != ".."
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
        && (slashes || s.matches('/').count() <= 1)
}

impl StoreInput {
    pub fn checked(&self, platform: &str) -> ApiResult<Document> {
        let countries = if self.countries.is_empty() {
            "all"
        } else {
            self.countries.as_str()
        };
        if !["all", "only"].contains(&countries) {
            return Err(field_error(
                "countries",
                "Choose every country or only some.",
            ));
        }
        let len = if platform == "ios" { 3 } else { 2 };
        let mut territories: Vec<String> = self
            .territories
            .iter()
            .map(|t| t.trim().to_uppercase())
            .collect();
        territories.sort();
        territories.dedup();
        if let Some(bad) = territories
            .iter()
            .find(|t| t.len() != len || !t.bytes().all(|b| b.is_ascii_uppercase()))
        {
            let example = if len == 3 { "USA or IND" } else { "US or IN" };
            return Err(field_error(
                "territories",
                format!("{bad} is not a country code of this store, like {example}."),
            ));
        }
        if countries == "only" && territories.is_empty() {
            return Err(field_error("territories", "Choose at least one country."));
        }
        let distribution = if self.distribution.is_empty() {
            "public"
        } else {
            self.distribution.as_str()
        };
        if !["public", "custom"].contains(&distribution)
            || (distribution == "custom" && platform != "ios")
        {
            return Err(field_error(
                "distribution",
                "Only an App Store app can be a custom app.",
            ));
        }
        let (repo, path, reference) = (
            self.repo.trim(),
            self.path.trim().trim_matches('/'),
            self.reference.trim(),
        );
        if !repo.is_empty() && !plain(repo, false) {
            return Err(field_error(
                "repo",
                "Name the repository like owner/repository.",
            ));
        }
        if !path.is_empty() && !plain(path, true) {
            return Err(field_error(
                "path",
                "Use a folder like fastlane or app/store.",
            ));
        }
        if !reference.is_empty() && !plain(reference, true) {
            return Err(field_error("ref", "Use a branch like main."));
        }
        let contact = [
            &self.contact_first_name,
            &self.contact_last_name,
            &self.contact_email,
            &self.contact_phone,
        ]
        .map(|c| c.trim().to_owned());
        let filled = contact.iter().filter(|c| !c.is_empty()).count();
        if filled != 0 && filled != 4 {
            let gap = CONTACT
                .iter()
                .zip(&contact)
                .find(|(_, c)| c.is_empty())
                .map_or("contactFirstName", |(k, _)| *k);
            return Err(field_error(
                gap,
                "Fill in the whole App Review contact, or none of it.",
            ));
        }
        let email = &contact[2];
        if !email.is_empty()
            && (!email.contains('@') || email.contains(char::is_whitespace) || email.len() > 200)
        {
            return Err(field_error("contactEmail", "Use an email address."));
        }
        let phone = &contact[3];
        let digits = phone.chars().filter(char::is_ascii_digit).count();
        if !phone.is_empty() && (!phone.starts_with('+') || !(8..=15).contains(&digits)) {
            return Err(field_error(
                "contactPhone",
                "Use a phone number with its country code, like +14155550100.",
            ));
        }
        if contact.iter().any(|c| c.chars().count() > 100) {
            return Err(field_error(
                "contactFirstName",
                "Use at most 100 characters.",
            ));
        }
        let mut d = doc! { "countries": countries, "territories": territories, "distribution": distribution,
        "repo": repo, "path": path, "ref": reference };
        for (k, v) in CONTACT.iter().zip(contact) {
            d.insert(*k, v);
        }
        Ok(d)
    }
}

pub async fn save_settings(
    records: &Records,
    org: &str,
    id: &str,
    input: &StoreInput,
    by: &str,
) -> ApiResult<Value> {
    let app = apps::app(records, org, id).await?;
    store_of(&app.platform).ok_or_else(|| clash("A desktop app is in no store."))?;
    let row = input.checked(&app.platform)?;
    let which = doc! { "_id": id, "orgId": org };
    table(records, apps::APPS)
        .update_one(which, doc! { "$set": { "store": row } })
        .await?;
    trail::note(records, org, &app.thing(), "Store settings changed", by).await?;
    Ok(json!({ "settings": settings_shown(&apps::app(records, org, id).await?) }))
}

// ---- What the store says ----

/// What the store said of an app, kept or asked now: `{ reading, error, at }`.
pub async fn reading(
    records: &Records,
    org: &str,
    app: &App,
    fresh: bool,
    by: &str,
) -> ApiResult<Value> {
    let key = format!("{org}:{}", app.id);
    let rows = table(records, READS);
    if !fresh && let Some(d) = rows.find_one(doc! { "_id": &key }).await? {
        let at = whole(&d, "at");
        if DateTime::now().timestamp_millis() - at < FRESH_MS {
            let said: Value = serde_json::from_str(word(&d, "reading")).unwrap_or(Value::Null);
            return Ok(json!({ "reading": said, "error": word(&d, "error"), "at": format(at) }));
        }
    }
    let (said, error) = match ask(records, org, app, "readiness", json!({}), by).await {
        Ok(v) => (v, String::new()),
        Err(e) if e.status == axum::http::StatusCode::BAD_GATEWAY => (Value::Null, e.message),
        Err(e) => return Err(e),
    };
    let now = DateTime::now();
    let row = doc! { "_id": &key, "orgId": org, "app": &app.id, "reading": said.to_string(), "error": &error, "at": now };
    rows.replace_one(doc! { "_id": &key }, row)
        .upsert(true)
        .await?;
    Ok(json!({ "reading": said, "error": error, "at": format(now.timestamp_millis()) }))
}

/// Forgets what the store said, after something was changed there.
pub async fn forget(records: &Records, org: &str, app: &str) -> ApiResult<()> {
    table(records, READS)
        .delete_one(doc! { "_id": format!("{org}:{app}") })
        .await?;
    Ok(())
}

fn item(
    key: &str,
    label: &str,
    state: &str,
    detail: impl Into<String>,
    fix: impl Into<String>,
) -> Value {
    json!({ "key": key, "label": label, "state": state, "detail": detail.into(), "fix": fix.into() })
}

fn texts(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().trim().to_owned()
}

/// The pre-flight checks of an app against what its store said, each with the exact fix. `local` are the listings
/// written here (a listing waiting to be pushed counts as a fix in reach, not as done).
pub fn checklist(app: &App, said: &Value, error: &str) -> Vec<Value> {
    let Some((store, _)) = store_of(&app.platform) else {
        return Vec::new();
    };
    let ios = app.platform == "ios";
    let console = if ios {
        "App Store Connect"
    } else {
        "Play Console"
    };
    if !error.is_empty() {
        return vec![item(
            "connection",
            "Store connection",
            "stop",
            error,
            format!(
                "Connect {console} in Integrations → Mobile stores with a key that can manage {}.",
                app.identifier
            ),
        )];
    }
    if said["found"] != json!(true) {
        let how = if ios {
            "My Apps → + → New App"
        } else {
            "Home → Create app"
        };
        return vec![item(
            "store-app",
            "App in the store",
            "stop",
            format!("{store} has no app with the identifier {}.", app.identifier),
            format!(
                "Create it in {console} ({how}) with exactly this identifier, or correct the identifier here."
            ),
        )];
    }
    let mut out = Vec::new();
    let s = settings_shown(app);
    if ios {
        ios_checks(&mut out, said, &s);
    } else {
        android_checks(&mut out, said);
    }
    out.push(countries_check(app, said, &s));
    if ios && s["distribution"] == "custom" {
        out.push(item("custom-app", "Custom app", "warn",
            "This app is only for the organizations you name; App Review checks that they exist.",
            "In App Store Connect → Pricing and Availability → App Distribution Methods choose Private, and add each organization's Apple Business Manager ID. Follow the custom app guide below."));
    }
    out
}

fn ios_checks(out: &mut Vec<Value>, said: &Value, s: &Value) {
    let open = &said["open"];
    if open.is_null() {
        out.push(item("version", "Version open for changes", "stop", "No version can be changed in App Store Connect.",
            "In App Store Connect open the app, choose + Version under iOS App, and give it the next version number."));
    } else {
        out.push(item(
            "version",
            "Version open for changes",
            "pass",
            format!("{} is {}.", texts(open, "version"), texts(open, "state")),
            "",
        ));
        let attached = said["build"] == "attached";
        out.push(item("build", "Build of the version", if attached { "pass" } else { "stop" },
            if attached { "A build is attached." } else { "The open version has no build." },
            if attached { "" } else { "Upload the build with Xcode or Transporter, then use Send to App Review here: it attaches the build once Apple has processed it." }));
    }
    let locales = said["locales"].as_array().cloned().unwrap_or_default();
    let mut gaps: Vec<String> = Vec::new();
    for l in &locales {
        let missing: Vec<&str> = [
            ("name", "name"),
            ("description", "description"),
            ("keywords", "keywords"),
        ]
        .iter()
        .filter(|(k, _)| texts(l, k).is_empty())
        .map(|(_, w)| *w)
        .collect();
        if !missing.is_empty() {
            gaps.push(format!("{}: {}", texts(l, "locale"), missing.join(", ")));
        }
    }
    out.push(if locales.is_empty() || !gaps.is_empty() {
        item("listing", "Store listing", "stop",
            if gaps.is_empty() { "The listing has no language yet.".to_owned() } else { format!("Missing {}.", gaps.join("; ")) },
            "Fill these in under Store listing here and push it, or sync the listing files of the repository.")
    } else {
        item("listing", "Store listing", "pass", format!("{} languages are complete.", locales.len()), "")
    });
    let bare: Vec<String> = locales
        .iter()
        .filter(|l| l["screenshots"].as_u64().unwrap_or(0) == 0)
        .map(|l| texts(l, "locale"))
        .collect();
    out.push(if bare.is_empty() && !locales.is_empty() {
        item("screenshots", "iPhone screenshots", "pass", "Every language has screenshots.", "")
    } else {
        item("screenshots", "iPhone screenshots", "stop", format!("No screenshots in {}.", if bare.is_empty() { "any language".into() } else { bare.join(", ") }),
            "Add 6.9-inch iPhone screenshots (1320 × 2868) under Store listing, or put them in screenshots/<language>/ of the repository and sync.")
    });
    let privacy = said["privacyUrl"] == json!(true);
    out.push(item("privacy", "Privacy policy address", if privacy { "pass" } else { "stop" },
        if privacy { "A privacy policy address is set." } else { "No privacy policy address is set." },
        if privacy { "" } else { "Add it in App Store Connect → App Information → Privacy Policy URL, or as privacy_url.txt in the repository." }));
    let (state, detail, fix) = match said["ageRating"].as_str().unwrap_or_default() {
        "set" => ("pass", "The age rating questions are answered.", ""),
        "unset" => (
            "stop",
            "Nobody answered the age rating questions.",
            "Answer them in App Store Connect → App Information → Age Rating.",
        ),
        _ => (
            "unknown",
            "App Store Connect did not say whether the age rating is answered.",
            "Check App Store Connect → App Information → Age Rating.",
        ),
    };
    out.push(item("age-rating", "Age rating", state, detail, fix));
    let c = &said["contact"];
    let in_store =
        c["name"] == json!(true) && c["email"] == json!(true) && c["phone"] == json!(true);
    let here = CONTACT.iter().all(|k| !texts(s, k).is_empty());
    if !open.is_null() {
        out.push(match (in_store, here) {
            (true, _) => item("review-contact", "App Review contact", "pass", "App Review knows whom to contact.", ""),
            (false, true) => item("review-contact", "App Review contact", "warn", "App Store Connect has no complete contact; the one in Store settings is written when the version is sent.", ""),
            _ => item("review-contact", "App Review contact", "stop", "App Review has no complete contact.",
                "Fill in the App Review contact (name, email, phone) in Store settings here."),
        });
        if c["demoRequired"] == json!(true) && c["demo"] != json!(true) {
            out.push(item("demo-account", "Demo account", "stop", "App Review needs a demo account to sign in, and none is given.",
                "Give the user name and password in App Store Connect → the version → App Review Information → Sign-in required."));
        }
    }
}

fn android_checks(out: &mut Vec<Value>, said: &Value) {
    let lang = texts(said, "defaultLanguage");
    let listing = said["listings"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| texts(l, "locale") == lang)
        .cloned()
        .unwrap_or_default();
    let missing: Vec<&str> = [
        ("title", "title"),
        ("shortDescription", "short description"),
        ("fullDescription", "full description"),
    ]
    .iter()
    .filter(|(k, _)| texts(&listing, k).is_empty())
    .map(|(_, w)| *w)
    .collect();
    out.push(if missing.is_empty() {
        item("listing", "Store listing", "pass", format!("The {lang} listing is complete."), "")
    } else {
        item("listing", "Store listing", "stop", format!("The {lang} listing has no {}.", missing.join(", ")),
            "Fill these in under Store listing here and push it, or sync the listing files of the repository.")
    });
    let count = |k: &str| said["images"][k].as_u64().unwrap_or(0);
    for (key, label, need, fix) in [
        (
            "icon",
            "App icon",
            1,
            "Add a 512 × 512 PNG icon under Store listing, or as images/icon.png in the repository.",
        ),
        (
            "featureGraphic",
            "Feature graphic",
            1,
            "Add a 1024 × 500 feature graphic under Store listing, or as images/featureGraphic.png in the repository.",
        ),
        (
            "phoneScreenshots",
            "Phone screenshots",
            2,
            "Add at least 2 phone screenshots under Store listing, or in images/phoneScreenshots/ of the repository.",
        ),
    ] {
        let has = count(key);
        out.push(if has >= need {
            item(
                key,
                label,
                "pass",
                format!("{has} in the {lang} listing."),
                "",
            )
        } else {
            item(
                key,
                label,
                "stop",
                format!("The {lang} listing has {has}; Google Play needs {need}."),
                fix,
            )
        });
    }
    let email = !texts(said, "contactEmail").is_empty();
    out.push(item("contact-email", "Contact email", if email { "pass" } else { "stop" },
        if email { "People can write to the developer." } else { "The app has no contact email." },
        if email { "" } else { "Add it in Play Console → Grow → Store presence → Store settings → Store listing contact details." }));
    let uploaded = said["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| t["releases"].as_array().is_some_and(|r| !r.is_empty()));
    out.push(item(
        "release",
        "A release in a track",
        if uploaded { "pass" } else { "warn" },
        if uploaded {
            "A release has been uploaded."
        } else {
            "Nothing was uploaded to any track yet."
        },
        if uploaded {
            ""
        } else {
            "Upload the first app bundle to the internal testing track in Play Console."
        },
    ));
}

/// The countries the store sells in against the ones chosen here.
fn countries_check(app: &App, said: &Value, s: &Value) -> Value {
    let all = s["countries"] == "all";
    let mut chosen: Vec<String> = s["territories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().map(str::to_owned))
        .collect();
    chosen.sort();
    let (matches, detail) = if app.platform == "ios" {
        let list = said["territories"].as_array().cloned().unwrap_or_default();
        let mut open: Vec<String> = list
            .iter()
            .filter(|t| t["available"] == json!(true))
            .map(|t| texts(t, "id"))
            .collect();
        open.sort();
        let same = !list.is_empty()
            && if all {
                open.len() == list.len()
            } else {
                open == chosen
            };
        (
            same,
            format!(
                "The App Store sells it in {} of {} countries.",
                open.len(),
                list.len()
            ),
        )
    } else {
        let mut open: Vec<String> = said["countries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c.as_str().map(str::to_owned))
            .collect();
        open.sort();
        let rest = said["restOfWorld"] == json!(true);
        (
            if all { rest } else { !rest && open == chosen },
            if rest {
                "Google Play sells it everywhere.".to_owned()
            } else {
                format!("Google Play sells it in {} countries.", open.len())
            },
        )
    };
    let fix = if app.platform == "ios" {
        "Push the countries chosen in Store settings with Push availability."
    } else {
        "Google Play lets no other tool change the countries: set them in Play Console → Test and release → Production → Countries / regions."
    };
    if matches {
        item("countries", "Countries", "pass", detail, "")
    } else {
        let want = if all {
            "every country".to_owned()
        } else {
            chosen.join(", ")
        };
        item(
            "countries",
            "Countries",
            "warn",
            format!("{detail} Store settings say {want}."),
            fix,
        )
    }
}

/// One app with what its store says, its checklist and what was written here.
pub async fn detail(
    records: &Records,
    org: &str,
    id: &str,
    fresh: bool,
    by: &str,
) -> ApiResult<Value> {
    let app = apps::app(records, org, id).await?;
    store_of(&app.platform).ok_or_else(|| clash("A desktop app is in no store."))?;
    let r = reading(records, org, &app, fresh, by).await?;
    let checks = checklist(&app, &r["reading"], r["error"].as_str().unwrap_or_default());
    Ok(json!({
        "app": { "id": app.id, "name": app.name, "platform": app.platform, "identifier": app.identifier },
        "settings": settings_shown(&app), "reading": r["reading"], "error": r["error"], "readAt": r["at"], "checklist": checks,
        "listings": storework::listings(records, org, id).await?, "reviews": storework::reviews(records, org, id).await?,
    }))
}

// ---- The table of every app ----

async fn newest(
    records: &Records,
    name: &str,
    org: &str,
    app: &str,
) -> ApiResult<Option<Document>> {
    Ok(table(records, name)
        .find_one(doc! { "orgId": org, "app": app })
        .sort(doc! { "at": -1 })
        .await?)
}

/// Every app in a store in one row: the version, what the store says, when it was last sent and what stops it.
pub async fn status(records: &Records, org: &str, fresh: bool, by: &str) -> ApiResult<Value> {
    let all: Vec<Document> = table(records, apps::APPS)
        .find(doc! { "orgId": org, "platform": { "$in": ["ios", "android"] } })
        .sort(doc! { "name": 1, "platform": 1 })
        .await?
        .try_collect()
        .await?;
    let mut rows = Vec::new();
    for d in &all {
        let app = apps::app(records, org, word(d, "_id")).await?;
        let r = reading(records, org, &app, fresh, by).await?;
        let said = &r["reading"];
        let checks = checklist(&app, said, r["error"].as_str().unwrap_or_default());
        let build = newest(records, apps::BUILDS, org, &app.id).await?;
        let sent = newest(records, apps::RELEASES, org, &app.id).await?;
        let version = build
            .as_ref()
            .map(|b| format!("{} ({})", word(b, "version"), whole(b, "number")));
        let state = if app.platform == "ios" {
            texts(&said["open"], "state")
        } else {
            said["tracks"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["track"] == "production")
                .and_then(|t| t["releases"][0]["status"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let (store, _) = store_of(&app.platform).unwrap_or_default();
        rows.push(json!({
            "id": app.id, "name": app.name, "platform": app.platform, "store": store, "identifier": app.identifier,
            "version": version, "storeState": state, "liveVersion": texts(said, "live"),
            "lastSent": sent.as_ref().map(|s| format(whole(s, "at"))), "lastSentVersion": sent.as_ref().map(|s| word(s, "version")),
            "blockers": checks.iter().filter(|c| c["state"] == "stop").cloned().collect::<Vec<_>>(),
            "warnings": checks.iter().filter(|c| c["state"] == "warn").count(),
            "error": r["error"], "readAt": r["at"],
        }));
    }
    Ok(json!({ "items": rows }))
}

// ---- Routes ----

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Fresh {
    pub refresh: bool,
}

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech";
    Router::new()
        .route(&format!("{t}/stores/status"), get(status_route))
        .route(&format!("{t}/apps/{{id}}/store"), get(one).put(change))
        .route(
            &format!("{t}/apps/{{id}}/store/availability"),
            post(push_countries),
        )
}

type Answer = ApiResult<Json<Value>>;

async fn status_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Fresh>,
) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = status(&s.records, &org, q.refresh, &user.email).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

async fn one(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Fresh>,
) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = detail(&s.records, &org, &id, q.refresh, &user.email).await?;
    v["canManage"] = json!(can_manage(&user, &access));
    Ok(Json(v))
}

async fn change(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<StoreInput>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    Ok(Json(
        save_settings(&s.records, &org, &id, &input, &by).await?,
    ))
}

/// Sells an App Store app in the countries of its settings. Google Play lets no tool change them.
pub async fn push_availability(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
) -> ApiResult<Value> {
    let app = apps::app(records, org, id).await?;
    if app.platform != "ios" {
        return Err(clash(
            "Google Play lets no other tool change the countries: set them in Play Console → Test and release → Production → Countries / regions.",
        ));
    }
    let s = settings_shown(&app);
    let args = json!({ "all": s["countries"] == "all", "territories": s["territories"] });
    let said = ask(records, org, &app, "availability-set", args, by).await?;
    forget(records, org, id).await?;
    let what = if said["already"] == json!(true) {
        "Countries checked: the App Store had them already".to_owned()
    } else {
        format!(
            "Countries pushed to the App Store ({} changed)",
            said["changed"]
        )
    };
    trail::note(records, org, &app.thing(), &what, by).await?;
    Ok(json!({ "result": said, "message": what }))
}

async fn push_countries(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    Ok(Json(push_availability(&s.records, &org, &id, &by).await?))
}
