//! What Tech writes to the stores through Integrations: the listing of an app per language (written here, then pushed
//! with one button), the listing files kept in the code host (synced by Integrations, which reads them through the
//! organization's GitHub connection), and a version sent to App Review with a log of every step.

use crate::apps::{self, App};
use crate::appstores::{Fresh, ask, forget, settings_shown, table};
use crate::clock::format;
use crate::monitors::whole;
use crate::routes::{clash, field_error, manager, member};
use crate::trail;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde::Deserialize;
use serde_json::{Value, json};

pub const LISTINGS: &str = "tech_store_listings";
pub const REVIEWS: &str = "tech_store_reviews";
const LANGUAGES: u64 = 12;
const SCREENS: usize = 10;

// ---- The listing ----

/// One language of a listing. The App Store shows `title` as the name, Google Play as the title.
#[derive(schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ListingInput {
    pub title: String,
    pub subtitle: String,
    pub short_description: String,
    pub description: String,
    pub keywords: String,
    pub promotional_text: String,
    pub whats_new: String,
    pub screenshots: Vec<String>,
    pub icon: String,
    pub feature_graphic: String,
}

/// The longest text each store takes, and the fields a platform does not have.
fn limits(ios: bool) -> [(&'static str, usize); 7] {
    if ios {
        [
            ("title", 30),
            ("subtitle", 30),
            ("shortDescription", 0),
            ("description", 4000),
            ("keywords", 100),
            ("promotionalText", 170),
            ("whatsNew", 4000),
        ]
    } else {
        [
            ("title", 30),
            ("subtitle", 0),
            ("shortDescription", 80),
            ("description", 4000),
            ("keywords", 0),
            ("promotionalText", 0),
            ("whatsNew", 500),
        ]
    }
}

pub fn locale_ok(s: &str) -> bool {
    let mut parts = s.split('-');
    let first = parts.next().unwrap_or_default();
    s.split('-').count() <= 3
        && (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| (2..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn https(key: &str, url: &str) -> ApiResult<()> {
    if url.starts_with("https://") && url.len() <= 500 && !url.contains(char::is_whitespace) {
        Ok(())
    } else {
        Err(field_error(
            key,
            "Use a picture address that starts with https://.",
        ))
    }
}

impl ListingInput {
    fn checked(&self, ios: bool) -> ApiResult<Document> {
        let given = [
            &self.title,
            &self.subtitle,
            &self.short_description,
            &self.description,
            &self.keywords,
            &self.promotional_text,
            &self.whats_new,
        ];
        let mut d = Document::new();
        for ((key, max), text) in limits(ios).into_iter().zip(given) {
            let text = text.trim();
            if max == 0 && !text.is_empty() {
                return Err(field_error(key, "This store has no such field."));
            }
            if text.chars().count() > max {
                return Err(field_error(key, format!("Use at most {max} characters.")));
            }
            d.insert(key, text);
        }
        if self.screenshots.len() > SCREENS {
            return Err(field_error(
                "screenshots",
                format!("Use at most {SCREENS} screenshots."),
            ));
        }
        let shots: Vec<String> = self
            .screenshots
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        for s in &shots {
            https("screenshots", s)?;
        }
        let (icon, graphic) = (self.icon.trim(), self.feature_graphic.trim());
        for (key, url) in [("icon", icon), ("featureGraphic", graphic)] {
            if url.is_empty() {
                continue;
            }
            if ios {
                return Err(field_error(
                    key,
                    "The App Store takes the icon from the build.",
                ));
            }
            https(key, url)?;
        }
        d.extend(doc! { "screenshots": shots, "icon": icon, "featureGraphic": graphic });
        Ok(d)
    }
}

fn listing_shown(d: &Document) -> Value {
    let w = |k: &str| d.get_str(k).unwrap_or_default();
    let shots: Vec<&str> = d
        .get_array("screenshots")
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let pushed = whole(d, "pushedAt");
    json!({ "locale": w("locale"), "title": w("title"), "subtitle": w("subtitle"), "shortDescription": w("shortDescription"),
        "description": w("description"), "keywords": w("keywords"), "promotionalText": w("promotionalText"), "whatsNew": w("whatsNew"),
        "screenshots": shots, "icon": w("icon"), "featureGraphic": w("featureGraphic"), "by": w("by"), "at": format(whole(d, "at")),
        "pushedAt": (pushed > 0).then(|| format(pushed)) })
}

pub async fn listings(records: &Records, org: &str, app: &str) -> ApiResult<Vec<Value>> {
    let rows: Vec<Document> = table(records, LISTINGS)
        .find(doc! { "orgId": org, "app": app })
        .sort(doc! { "locale": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(listing_shown).collect())
}

async fn in_store(records: &Records, org: &str, id: &str) -> ApiResult<App> {
    let app = apps::app(records, org, id).await?;
    if crate::appstores::store_of(&app.platform).is_none() {
        return Err(clash("A desktop app is in no store."));
    }
    Ok(app)
}

pub async fn save_listing(
    records: &Records,
    org: &str,
    id: &str,
    locale: &str,
    input: &ListingInput,
    by: &str,
) -> ApiResult<Value> {
    let app = in_store(records, org, id).await?;
    if !locale_ok(locale) {
        return Err(field_error("locale", "Use a language like en-US."));
    }
    let mut row = input.checked(app.platform == "ios")?;
    let key = format!("{org}:{id}:{locale}");
    let rows = table(records, LISTINGS);
    let exists = rows.find_one(doc! { "_id": &key }).await?.is_some();
    if !exists
        && rows
            .count_documents(doc! { "orgId": org, "app": id })
            .await?
            >= LANGUAGES
    {
        return Err(field_error(
            "locale",
            format!("Keep at most {LANGUAGES} languages."),
        ));
    }
    row.extend(doc! { "_id": &key, "orgId": org, "app": id, "locale": locale, "by": by, "at": DateTime::now() });
    rows.replace_one(doc! { "_id": &key }, &row)
        .upsert(true)
        .await?;
    trail::note(
        records,
        org,
        &app.thing(),
        &format!("Store listing {locale} saved"),
        by,
    )
    .await?;
    Ok(json!({ "listing": listing_shown(&row) }))
}

pub async fn remove_listing(
    records: &Records,
    org: &str,
    id: &str,
    locale: &str,
    by: &str,
) -> ApiResult<()> {
    let app = in_store(records, org, id).await?;
    let gone = table(records, LISTINGS)
        .delete_one(doc! { "_id": format!("{org}:{id}:{locale}") })
        .await?;
    if gone.deleted_count == 0 {
        return Err(portal_engine::error::ApiError::not_found(
            "This language is gone.",
        ));
    }
    trail::note(
        records,
        org,
        &app.thing(),
        &format!("Store listing {locale} removed"),
        by,
    )
    .await
}

/// The listing as the store of the platform names its parts.
fn for_store(l: &Value, ios: bool) -> Value {
    let shots = l["screenshots"].clone();
    if ios {
        json!({ "locale": l["locale"], "name": l["title"], "subtitle": l["subtitle"], "description": l["description"],
            "keywords": l["keywords"], "promotionalText": l["promotionalText"], "whatsNew": l["whatsNew"],
            "screenshots": if shots.as_array().is_some_and(|s| !s.is_empty()) { shots } else { Value::Null } })
    } else {
        json!({ "locale": l["locale"], "title": l["title"], "shortDescription": l["shortDescription"], "fullDescription": l["description"],
            "screenshots": if shots.as_array().is_some_and(|s| !s.is_empty()) { shots } else { Value::Null },
            "icon": l["icon"], "featureGraphic": l["featureGraphic"] })
    }
}

/// Every language written here goes to the store in one push.
pub async fn push_listing(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let app = in_store(records, org, id).await?;
    let all = listings(records, org, id).await?;
    if all.is_empty() {
        return Err(clash("Write the listing of at least one language first."));
    }
    let ios = app.platform == "ios";
    let locales: Vec<Value> = all.iter().map(|l| for_store(l, ios)).collect();
    let said = ask(
        records,
        org,
        &app,
        "listing-save",
        json!({ "locales": locales }),
        by,
    )
    .await?;
    table(records, LISTINGS)
        .update_many(
            doc! { "orgId": org, "app": id },
            doc! { "$set": { "pushedAt": DateTime::now() } },
        )
        .await?;
    forget(records, org, id).await?;
    let what = format!("Store listing pushed ({} languages)", all.len());
    trail::note(records, org, &app.thing(), &what, by).await?;
    Ok(json!({ "result": said, "message": what }))
}

/// The listing files of the repository named in the settings go to the store.
pub async fn sync_assets(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let app = in_store(records, org, id).await?;
    let s = settings_shown(&app);
    if s["repo"] == "" {
        return Err(field_error(
            "repo",
            "Name the repository of the listing files in Store settings first.",
        ));
    }
    let args = json!({ "repo": s["repo"], "path": s["path"], "ref": s["ref"] });
    let said = ask(records, org, &app, "assets-sync", args, by).await?;
    forget(records, org, id).await?;
    let what = format!(
        "Listing files synced from {} ({} languages)",
        s["repo"].as_str().unwrap_or_default(),
        said["languages"]
    );
    trail::note(records, org, &app.thing(), &what, by).await?;
    Ok(json!({ "result": said, "message": what }))
}

// ---- App Review ----

fn review_shown(d: &Document) -> Value {
    let w = |k: &str| d.get_str(k).unwrap_or_default();
    let steps: Value = serde_json::from_str(w("steps")).unwrap_or_else(|_| json!([]));
    json!({ "id": w("_id"), "version": w("version"), "build": whole(d, "build"), "status": w("status"), "steps": steps,
        "by": w("by"), "at": format(whole(d, "at")) })
}

pub async fn reviews(records: &Records, org: &str, app: &str) -> ApiResult<Vec<Value>> {
    let rows: Vec<Document> = table(records, REVIEWS)
        .find(doc! { "orgId": org, "app": app })
        .sort(doc! { "at": -1 })
        .limit(10)
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(review_shown).collect())
}

#[derive(schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewInput {
    /// The id of a production build of the app.
    pub build: String,
}

/// Sends a build's version to App Review: Apple attaches the build once it is processed (until then the push waits
/// and can be tried again), the App Review contact is checked, and every step is written down.
pub async fn submit_review(
    records: &Records,
    org: &str,
    id: &str,
    input: &ReviewInput,
    by: &str,
) -> ApiResult<Value> {
    let app = in_store(records, org, id).await?;
    if app.platform != "ios" {
        return Err(clash(
            "Only App Store versions go to App Review from here; Google Play reviews each release it gets.",
        ));
    }
    let which = doc! { "_id": &input.build, "orgId": org, "app": id };
    let b = table(records, apps::BUILDS).find_one(which).await?;
    let b = b.ok_or_else(|| field_error("build", "Choose one of the builds."))?;
    if b.get_str("status") != Ok("built") || b.get_str("environment") != Ok("production") {
        return Err(field_error(
            "build",
            "Choose a production build that was built.",
        ));
    }
    let (version, number) = (
        b.get_str("version").unwrap_or_default().to_owned(),
        whole(&b, "number"),
    );
    let s = settings_shown(&app);
    let contact = json!({ "contactFirstName": s["contactFirstName"], "contactLastName": s["contactLastName"],
        "contactEmail": s["contactEmail"], "contactPhone": s["contactPhone"] });
    let args = json!({ "version": version, "build": number.to_string(), "contact": contact });
    let said = ask(records, org, &app, "review-submit", args, by).await?;
    let status = said["status"].as_str().unwrap_or("failed").to_owned();
    let row = doc! { "_id": token(12), "orgId": org, "app": id, "version": &version, "build": number, "status": &status,
    "steps": said["steps"].to_string(), "by": by, "at": DateTime::now() };
    table(records, REVIEWS).insert_one(&row).await?;
    forget(records, org, id).await?;
    let what = match status.as_str() {
        "submitted" => format!("{version} ({number}) sent to App Review"),
        "waiting" => format!("{version} ({number}) waits for Apple to process the build"),
        _ => format!("{version} ({number}) could not be sent to App Review"),
    };
    trail::note(records, org, &app.thing(), &what, by).await?;
    Ok(json!({ "review": review_shown(&row), "message": what }))
}

// ---- Routes ----

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/apps/{id}/store";
    Router::new()
        .route(
            &format!("{t}/listings/{{locale}}"),
            put(save_one).delete(drop_one),
        )
        .route(&format!("{t}/listings/push"), post(push_all))
        .route(&format!("{t}/assets-sync"), post(sync))
        .route(&format!("{t}/review"), post(review).get(review_log))
}

type Answer = ApiResult<Json<Value>>;
type Three = Path<(String, String, String)>;

async fn save_one(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, locale)): Three,
    Json(input): Json<ListingInput>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    Ok(Json(
        save_listing(&s.records, &org, &id, &locale, &input, &by).await?,
    ))
}

async fn drop_one(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, locale)): Three,
) -> ApiResult<StatusCode> {
    let by = manager(&s, &h, &org).await?.email;
    remove_listing(&s.records, &org, &id, &locale, &by).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn push_all(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    Ok(Json(push_listing(&s.records, &org, &id, &by).await?))
}

async fn sync(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    Ok(Json(sync_assets(&s.records, &org, &id, &by).await?))
}

async fn review(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ReviewInput>,
) -> Answer {
    let by = manager(&s, &h, &org).await?.email;
    Ok(Json(
        submit_review(&s.records, &org, &id, &input, &by).await?,
    ))
}

async fn review_log(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(_): Query<Fresh>,
) -> Answer {
    member(&s, &h, &org).await?;
    in_store(&s.records, &org, &id).await?;
    Ok(Json(
        json!({ "items": reviews(&s.records, &org, &id).await? }),
    ))
}
