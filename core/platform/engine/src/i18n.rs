//! The language of the screens (`portals/localization/README.md`). English is the source: every label, button and message is
//! written in English in the definition and the web app, and shown in English when there is no translation.
//!
//! The Localization portal owns an organization's languages and its approved texts. It tells each portal about them
//! by event, and each portal keeps its own copy here, so it never asks anyone while somebody works in it:
//!
//! | Event in | Kept in |
//! | --- | --- |
//! | `localization.languages.snapshot` | [`LANGUAGES`]: which languages are on, and the default |
//! | `localization.texts-<portal>.snapshot` | [`TEXTS`]: one bundle per organization and language |
//! | `localization.people.snapshot`, `*.person-languages.updated` | [`PEOPLE`]: the language each person chose |
//! | `admin.app-settings.*`, `admin.screen-formats.snapshot` | [`FORMATS`]: how dates and times read, and the time zone ([`Records::today`]) |
//!
//! The other way round a portal tells Localization which texts it shows (`<portal>.screen-texts.snapshot`): those of
//! its definition, and those its web app was built with (`texts.json` in the web folder, written by
//! `ui/scripts/texts.mjs`).

use crate::auth::{Formats, User};
use crate::def::PortalDef;
use crate::error::{ApiError, ApiResult};
use crate::events::{Envelope, OUTBOX};
use crate::http::AppState;
use crate::records::Records;
use crate::setup::SNAPSHOT_REQUEST;
use crate::values::stamp;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::error::Error;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

pub const LANGUAGES: &str = "_i18n_languages";
pub const TEXTS: &str = "_i18n_texts";
pub const PEOPLE: &str = "_i18n_people";
pub const FORMATS: &str = "_i18n_formats";
const CATALOG: &str = "_i18n_catalog";
/// The language every text is written in.
pub const SOURCE: &str = "en";
/// The longest text that can be translated.
pub const TEXT_MAX: usize = 2000;
const USES_MAX: usize = 60;

pub const LANGUAGES_EVENT: &str = "localization.languages.snapshot";
pub const PEOPLE_EVENT: &str = "localization.people.snapshot";
/// The Localization portal asks every portal which texts it shows.
pub const REQUEST_EVENT: &str = "localization.text-requests.created";
const FORMATS_EVENT: &str = "admin.screen-formats.snapshot";
const CHOICE_SUFFIX: &str = ".person-languages.updated";
/// `<portal>.screen-texts.snapshot`
pub const SCREEN_TEXTS_SUFFIX: &str = ".screen-texts.snapshot";

/// The event that brings `portal` an organization's texts in one language.
pub fn texts_event(portal: &str) -> String {
    format!("localization.texts-{portal}.snapshot")
}

pub(crate) fn bindings(records: &Records) -> Vec<String> {
    vec![
        LANGUAGES_EVENT.to_owned(),
        texts_event(&records.def.id),
        PEOPLE_EVENT.to_owned(),
        REQUEST_EVENT.to_owned(),
        FORMATS_EVENT.to_owned(),
        format!("*{CHOICE_SUFFIX}"),
    ]
}

/// One language people can choose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Language {
    /// `hi`, `pt-BR`
    pub code: String,
    /// Its name in English.
    pub name: String,
    /// Its name in itself: "हिन्दी".
    pub native_name: String,
    /// Written from right to left.
    #[serde(default)]
    pub rtl: bool,
}

impl Language {
    pub fn english() -> Self {
        Self {
            code: SOURCE.into(),
            name: "English".into(),
            native_name: "English".into(),
            rtl: false,
        }
    }
}

/// Texts of one language: English text → translation. A translation is a text, or an object of plural forms
/// (`{ "one": "…", "other": "…" }`). `places` holds the ones that read differently in one place (`leads`,
/// `leads.stage`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    #[serde(default)]
    pub texts: BTreeMap<String, Value>,
    #[serde(default)]
    pub places: BTreeMap<String, BTreeMap<String, Value>>,
}

impl Bundle {
    /// What `text` reads as at `place`: there, else in the module, else everywhere.
    pub fn find(&self, place: &str, text: &str) -> Option<&Value> {
        let module = place.split('.').next().unwrap_or_default();
        [place, module]
            .iter()
            .find_map(|p| self.places.get(*p).and_then(|t| t.get(text)))
            .or_else(|| self.texts.get(text))
    }

    /// This language, with the organization's own English words where it has no translation.
    fn over(mut self, words: &Self) -> Self {
        for (place, texts) in &words.places {
            for (text, word) in texts {
                if self.find(place, text).is_none() {
                    self.places
                        .entry(place.clone())
                        .or_default()
                        .insert(text.clone(), word.clone());
                }
            }
        }
        for (text, word) in &words.texts {
            self.texts
                .entry(text.clone())
                .or_insert_with(|| word.clone());
        }
        self
    }
}

/// Keeps `set` under `id` unless something as new (by `key`) is there.
async fn keep(
    records: &Records,
    coll: &str,
    id: &str,
    key: &str,
    value: impl Into<Bson>,
    mut set: Document,
) -> Result<(), String> {
    let value = value.into();
    set.insert(key, value.clone());
    let done = records
        .db
        .collection::<Document>(coll)
        .update_one(
            doc! { "_id": id, "$or": [{ key: { "$lt": value } }, { key: Bson::Null }] },
            doc! { "$set": set },
        )
        .upsert(true)
        .await;
    match done {
        Err(e) if !crate::tenancy::is_duplicate(&e) => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub(crate) async fn queue(records: &Records, ev: &Envelope) -> Result<(), Error> {
    let sent = records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await;
    match sent {
        Err(e) if !crate::tenancy::is_duplicate(&e) => return Err(e),
        _ => {}
    }
    records.outbox_ready.notify_one();
    Ok(())
}

pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let text = |k: &str| ev.data[k].as_str().unwrap_or_default();
    match ev.kind.as_str() {
        LANGUAGES_EVENT => {
            let all: Vec<Language> = serde_json::from_value(ev.data["languages"].clone())
                .map_err(|e| format!("bad languages: {e}"))?;
            let set = doc! {
                "default": text("default"),
                "languages": mongodb::bson::to_bson(&all).map_err(|e| e.to_string())?,
            };
            let version = ev.data["version"].as_i64().unwrap_or(0);
            keep(records, LANGUAGES, &ev.org_id, "version", version, set).await
        }
        PEOPLE_EVENT => {
            for p in ev.data["people"].as_array().into_iter().flatten() {
                choice(records, p).await?;
            }
            Ok(())
        }
        REQUEST_EVENT => send_catalog(records, None).await.map_err(|e| e.to_string()),
        SNAPSHOT_REQUEST if records.def.id == "admin" => {
            send_formats(records).await.map_err(|e| e.to_string())
        }
        k if k == texts_event(&records.def.id) => {
            let bundle: Bundle =
                serde_json::from_value(ev.data.clone()).map_err(|e| format!("bad texts: {e}"))?;
            // As text: an English text may hold dots and dollar signs, which a field name may not.
            let body = serde_json::to_string(&bundle).map_err(|e| e.to_string())?;
            let version = ev.data["version"].as_i64().unwrap_or(0);
            let id = key(&ev.org_id, text("locale"));
            keep(
                records,
                TEXTS,
                &id,
                "version",
                version,
                doc! { "body": body },
            )
            .await
        }
        k if k.ends_with(CHOICE_SUFFIX) => choice(records, &ev.data).await,
        k if k == FORMATS_EVENT || k.starts_with("admin.app-settings.") => {
            let v = &ev.data["values"];
            // With a time of its own: a portal that heard these settings before they told it the zone takes it now.
            if let Some(zone) = v["timeZone"].as_str() {
                let set = doc! { "timeZone": zone.trim() };
                keep(records, FORMATS, &ev.org_id, "zoneAt", &ev.occurred_at, set).await?;
            }
            let format = |k: &str| v[k].as_str().map(str::to_owned);
            let (Some(date), Some(time)) = (format("dateFormat"), format("timeFormat")) else {
                return Ok(());
            };
            let set = doc! { "dateFormat": date, "timeFormat": time };
            keep(records, FORMATS, &ev.org_id, "at", &ev.occurred_at, set).await
        }
        _ => Ok(()),
    }
}

fn key(org: &str, locale: &str) -> String {
    format!("{org}|{locale}")
}

/// Keeps the language a person chose (`""`: none, the organization's default).
async fn choice(records: &Records, v: &Value) -> Result<(), String> {
    let (Some(email), Some(language), Some(at)) = (
        v["email"].as_str(),
        v["language"].as_str(),
        v["at"].as_str(),
    ) else {
        return Ok(());
    };
    let set = doc! { "language": language };
    keep(records, PEOPLE, &email.to_lowercase(), "at", at, set).await
}

impl Records {
    /// Today's day key (`2026-12-19`) where `org` is: in the time zone of Admin's app settings, which a portal hears when
    /// it starts and at every change. The UTC day while there is none, or one that the database does not know.
    pub async fn today(&self, org: &str) -> String {
        let set = doc! { "$gt": ["$timeZone", ""] };
        let zone = doc! { "$cond": [set, "$timeZone", "UTC"] };
        let day =
            doc! { "$dateToString": { "date": "$$NOW", "format": "%Y-%m-%d", "timezone": zone } };
        let read = async {
            let mut rows = self
                .db
                .collection::<Document>(FORMATS)
                .aggregate([
                    doc! { "$match": { "_id": org } },
                    doc! { "$project": { "_id": 0, "day": day } },
                ])
                .await
                .ok()?;
            rows.advance().await.ok()?.then_some(())?;
            let row: Document = rows.deserialize_current().ok()?;
            row.get_str("day").ok().map(str::to_owned)
        };
        let utc = || {
            let now = stamp(DateTime::now());
            now.chars().take(10).collect()
        };
        read.await.unwrap_or_else(utc)
    }
}

/// Admin's answer to a portal that starts: how dates and times read and the time zone, for every organization that set it. A version of
/// the settings always travels under the same event id.
async fn send_formats(records: &Records) -> Result<(), Error> {
    if !records.events {
        return Ok(());
    }
    let mut rows = records
        .coll("app-settings")
        .find(doc! { "deletedAt": Bson::Null, "values.key": "default" })
        .await?;
    while let Some(row) = rows.try_next().await? {
        let (id, version) = (
            row.get_str("_id").unwrap_or_default(),
            row.get_i64("version").unwrap_or(0),
        );
        let values = row.get_document("values").ok();
        let of = |k: &str| values.and_then(|v| v.get_str(k).ok());
        let mut ev = Envelope::new(
            FORMATS_EVENT,
            &records.def.id,
            row.get_str("orgId").unwrap_or_default(),
            "",
            0,
            json!({ "title": "Formats", "values": { "dateFormat": of("dateFormat"), "timeFormat": of("timeFormat"), "timeZone": of("timeZone") } }),
        );
        ev.id = format!("screen-formats-zone-{id}-{version}");
        if let Ok(at) = row.get_datetime("updatedAt") {
            ev.occurred_at = stamp(*at);
        }
        queue(records, &ev).await?;
    }
    Ok(())
}

// What the web app gets

/// What one organization chose, as this portal knows it.
struct Settings {
    default: String,
    languages: Vec<Language>,
}

fn settings(d: Option<&Document>) -> Settings {
    let languages: Vec<Language> = d
        .and_then(|d| d.get("languages").cloned())
        .and_then(|l| mongodb::bson::from_bson(l).ok())
        .unwrap_or_else(|| vec![Language::english()]);
    let default = d
        .and_then(|d| d.get_str("default").ok())
        .filter(|d| languages.iter().any(|l| l.code == *d))
        .unwrap_or(SOURCE);
    Settings {
        default: default.to_owned(),
        languages,
    }
}

impl Settings {
    /// The language of a person: their own while the organization offers it, else the default.
    fn of(&self, chosen: Option<&str>) -> String {
        chosen
            .filter(|c| self.languages.iter().any(|l| l.code == *c))
            .unwrap_or(&self.default)
            .to_owned()
    }
}

async fn chosen(records: &Records, email: &str) -> Result<Option<String>, Error> {
    Ok(records
        .db
        .collection::<Document>(PEOPLE)
        .find_one(doc! { "_id": email.to_lowercase() })
        .await?
        .and_then(|d| d.get_str("language").ok().map(str::to_owned))
        .filter(|l| !l.is_empty()))
}

async fn by_id(
    records: &Records,
    coll: &str,
    ids: &[String],
) -> Result<HashMap<String, Document>, Error> {
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(coll)
        .find(doc! { "_id": { "$in": ids } })
        .projection(doc! { "body": 0 })
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?.to_owned(), d)))
        .collect())
}

/// The `i18n` of every organization in the session: null where nobody set a language or a format. The formats the
/// person chose for themselves (`own`) come before the organization's.
pub(crate) async fn for_session(
    records: &Records,
    user: &User,
    own: &Formats,
    orgs: &[String],
) -> Result<HashMap<String, Value>, Error> {
    let all = by_id(records, LANGUAGES, orgs).await?;
    let formats = by_id(records, FORMATS, orgs).await?;
    let chose = own.date.is_some() || own.time.is_some();
    if all.is_empty() && formats.is_empty() && !chose {
        return Ok(HashMap::new());
    }
    let mine = chosen(records, &user.email).await?;
    let known: Vec<(&String, Settings)> = orgs
        .iter()
        .filter(|o| chose || all.contains_key(*o) || formats.contains_key(*o))
        .map(|o| (o, settings(all.get(o))))
        .collect();
    let ids: Vec<String> = known
        .iter()
        .flat_map(|(o, s)| [key(o, &s.of(mine.as_deref())), key(o, SOURCE)])
        .collect();
    let bundles = by_id(records, TEXTS, &ids).await?;
    Ok(known
        .into_iter()
        .map(|(org, s)| {
            let locale = s.of(mine.as_deref());
            let f = formats.get(org);
            let format = |k: &str| f.and_then(|f| f.get_str(k).ok());
            let v = json!({
                "default": s.default, "languages": s.languages, "locale": locale,
                "chosen": mine.as_deref().filter(|m| *m == locale),
                "version": version(&bundles, org, &locale),
                "dateFormat": own.date.as_deref().or_else(|| format("dateFormat")),
                "timeFormat": own.time.as_deref().or_else(|| format("timeFormat")),
            });
            (org.clone(), v)
        })
        .collect())
}

/// Names the texts of a language together with the organization's own words: the browser keeps them until it changes.
/// Empty while there are none.
fn version(bundles: &HashMap<String, Document>, org: &str, locale: &str) -> String {
    let of = |l: &str| {
        bundles
            .get(&key(org, l))
            .and_then(|d| d.get_i64("version").ok())
            .unwrap_or(0)
    };
    match (of(locale), of(SOURCE)) {
        (0, 0) => String::new(),
        (own, words) => format!("{own}.{words}"),
    }
}

impl Records {
    /// The language `email` reads `org` in: their own choice while the organization offers it, else its default.
    pub async fn language(&self, org: &str, email: &str) -> ApiResult<String> {
        let all = by_id(self, LANGUAGES, &[org.to_owned()]).await?;
        Ok(settings(all.get(org)).of(chosen(self, email).await?.as_deref()))
    }

    /// The approved texts of `org` in `locale` for this portal, over the organization's own English words.
    pub async fn texts(&self, org: &str, locale: &str) -> ApiResult<Bundle> {
        let own = self.bundle(org, locale).await?;
        if locale == SOURCE {
            return Ok(own);
        }
        Ok(own.over(&self.bundle(org, SOURCE).await?))
    }

    async fn bundle(&self, org: &str, locale: &str) -> ApiResult<Bundle> {
        let row = self
            .db
            .collection::<Document>(TEXTS)
            .find_one(doc! { "_id": key(org, locale) })
            .await?;
        Ok(row
            .and_then(|d| serde_json::from_str(d.get_str("body").ok()?).ok())
            .unwrap_or_default())
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/i18n/{locale}", get(texts))
        .route("/o/{org}/language", put(choose))
}

/// `GET /api/o/:org/i18n/:locale`
async fn texts(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, locale)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    s.org(&headers, &org).await?;
    let all = by_id(&s.records, LANGUAGES, std::slice::from_ref(&org)).await?;
    if !settings(all.get(&org))
        .languages
        .iter()
        .any(|l| l.code == locale)
    {
        return Err(ApiError::not_found("This language is not switched on."));
    }
    let bundle = s.records.texts(&org, &locale).await?;
    Ok(Json(
        json!({ "locale": locale, "texts": bundle.texts, "places": bundle.places }),
    ))
}

#[derive(Deserialize)]
struct Choice {
    /// null: the organization's default.
    language: Option<String>,
}

/// `PUT /api/o/:org/language` `{ language }`: the signed-in person's language, in every portal.
async fn choose(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Choice>,
) -> ApiResult<Json<Value>> {
    let (user, _) = s.org(&headers, &org).await?;
    let all = by_id(&s.records, LANGUAGES, std::slice::from_ref(&org)).await?;
    let offered = settings(all.get(&org));
    let language = body.language.unwrap_or_default();
    if !language.is_empty() && !offered.languages.iter().any(|l| l.code == language) {
        return Err(ApiError::bad_request(
            "Choose one of the organization's languages.",
        ));
    }
    let email = user.email.to_lowercase();
    let at = stamp(DateTime::now());
    let data = json!({ "title": email, "email": email, "language": language, "at": at });
    choice(&s.records, &data)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    if s.records.events {
        let portal = &s.records.def.id;
        let kind = format!("{portal}{CHOICE_SUFFIX}");
        // Without an organization: the choice is the person's, not something that happened in one.
        queue(
            &s.records,
            &Envelope::new(&kind, portal, "", &email, 0, data),
        )
        .await?;
    }
    let chosen = Some(language.as_str()).filter(|l| !l.is_empty());
    Ok(Json(
        json!({ "locale": offered.of(chosen), "chosen": chosen }),
    ))
}

// What this portal shows

/// Where a text stands and what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    /// The module, or module and field (`leads`, `leads.stage`); "" for the rest of the portal.
    pub place: String,
    /// `menu`, `module`, `field`, `help`, `option`, `figure`, `chart`, `list`, `screen` or `message`.
    pub kind: String,
}

/// A text a portal shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenText {
    pub text: String,
    /// How it reads for one, when it counts something ("{{count}} lead" of "{{count}} leads").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one: Option<String>,
    pub uses: Vec<Use>,
}

#[derive(Default)]
struct Collector(BTreeMap<String, ScreenText>);

impl Collector {
    fn add(&mut self, place: &str, kind: &str, text: &str, one: Option<&str>) {
        let text = text.trim();
        if text.chars().count() > TEXT_MAX || !text.chars().any(char::is_alphabetic) {
            return;
        }
        let row = self.0.entry(text.to_owned()).or_insert_with(|| ScreenText {
            text: text.to_owned(),
            one: None,
            uses: Vec::new(),
        });
        if row.one.is_none() {
            row.one = one.map(str::to_owned);
        }
        let at = Use {
            place: place.to_owned(),
            kind: kind.to_owned(),
        };
        if row.uses.len() < USES_MAX && !row.uses.contains(&at) {
            row.uses.push(at);
        }
    }
}

/// The texts of `texts.json`, which `ui/scripts/texts.mjs` writes from the code.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CodeTexts {
    /// `t('…')`, `msg('…')`, and `[one, other]` of `tn(…)`.
    screen: Vec<Value>,
    /// What the server answers when something is wrong.
    message: Vec<Value>,
}

/// Every text of a definition and of the code, once each, with where it stands.
pub fn screen_texts(def: Option<&PortalDef>, code: &CodeTexts) -> Vec<ScreenText> {
    let mut all = Collector::default();
    if let Some(def) = def {
        all.add("", "menu", &def.name, None);
        all.add("", "help", &def.description, None);
        for s in &def.sections {
            let place = s.module.as_deref().unwrap_or_default();
            all.add(place, "menu", &s.label, None);
            all.add("", "menu", s.group.as_deref().unwrap_or_default(), None);
        }
        for m in &def.modules {
            all.add(&m.id, "module", &m.name, None);
            all.add(&m.id, "module", &m.singular, None);
            all.add(&m.id, "help", &m.description, None);
            for f in &m.fields {
                let place = format!("{}.{}", m.id, f.key);
                all.add(&place, "field", &f.label, None);
                all.add(&place, "help", f.help.as_deref().unwrap_or_default(), None);
                let wrong = f.pattern_message.as_deref().unwrap_or_default();
                all.add(&place, "message", wrong, None);
                for o in &f.options {
                    all.add(&place, "option", &o.label, None);
                }
            }
        }
        for k in &def.kpis {
            all.add(&k.module, "figure", &k.label, None);
            all.add(&k.module, "help", &k.hint, None);
        }
        for w in &def.widgets {
            all.add(&w.module, "chart", &w.title, None);
            all.add(&w.module, "help", &w.description, None);
        }
        for l in &def.option_lists {
            all.add("", "list", &l.name, None);
            all.add("", "help", &l.description, None);
        }
        for t in &def.tours {
            all.add("", "menu", &t.title, None);
            for s in &t.steps {
                all.add("", "help", &s.title, None);
                all.add("", "help", &s.text, None);
            }
        }
    }
    for (kind, texts) in [("screen", &code.screen), ("message", &code.message)] {
        for t in texts {
            match t {
                Value::String(t) => all.add("", kind, t, None),
                t => all.add("", kind, t[1].as_str().unwrap_or_default(), t[0].as_str()),
            }
        }
    }
    all.0.into_values().collect()
}

/// Works out which texts this portal shows and tells the Localization portal. The same texts always travel under the
/// same event id, so a restart tells nothing new.
pub async fn announce(records: &Records, web: &std::path::Path) -> Result<(), Error> {
    let code: CodeTexts = std::fs::read(web.join("texts.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let texts = json!(screen_texts(Some(&records.def), &code)).to_string();
    let hash: String = Sha256::digest(texts.as_bytes())
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect();
    records
        .db
        .collection::<Document>(CATALOG)
        .update_one(
            doc! { "_id": "texts" },
            doc! { "$set": { "hash": &hash, "texts": texts } },
        )
        .upsert(true)
        .await?;
    let id = format!("screen-texts-{}-{hash}", records.def.id);
    send_catalog(records, Some(id)).await
}

/// Tells the Localization portal what [`announce`] worked out, under `id` (None: a new one, it asked again).
async fn send_catalog(records: &Records, id: Option<String>) -> Result<(), Error> {
    if !records.events {
        return Ok(());
    }
    let row = records
        .db
        .collection::<Document>(CATALOG)
        .find_one(doc! { "_id": "texts" })
        .await?;
    let Some(row) = row else { return Ok(()) };
    let texts: Value =
        serde_json::from_str(row.get_str("texts").unwrap_or("[]")).unwrap_or_default();
    let def = &records.def;
    let mut data = Map::new();
    data.insert("title".into(), json!(def.name));
    data.insert("portal".into(), json!(def.id));
    data.insert("hash".into(), json!(row.get_str("hash").ok()));
    data.insert("texts".into(), texts);
    let kind = format!("{}{SCREEN_TEXTS_SUFFIX}", def.id);
    let mut ev = Envelope::new(&kind, &def.id, "", "", 0, Value::Object(data));
    if let Some(id) = id {
        ev.id = id;
    }
    queue(records, &ev).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle(v: Value) -> Bundle {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_organizations_words_stand_in_for_a_missing_translation() {
        let words = bundle(json!({
            "texts": { "Leads": "Enquiries", "Won": "Booked" },
            "places": { "leads.stage": { "Won": "Signed", "New": "Fresh" }, "deals": { "Won": "Closed" } },
        }));
        let hindi = bundle(
            json!({ "texts": { "Leads": "लीड्स" }, "places": { "leads": { "Won": "जीता" } } }),
        );
        let b = hindi.over(&words);
        let read = |place: &str, text: &str| b.find(place, text).and_then(Value::as_str);
        assert_eq!(read("", "Leads"), Some("लीड्स"));
        assert_eq!(read("leads.stage", "Won"), Some("जीता"));
        assert_eq!(read("leads.stage", "New"), Some("Fresh"));
        assert_eq!(read("deals.stage", "Won"), Some("Closed"));
        assert_eq!(read("tasks", "Won"), Some("Booked"));
        assert_eq!(read("tasks", "Lost"), None);
    }

    #[test]
    fn finds_every_text_of_a_definition_once() {
        let def = PortalDef::parse(crate::testdata::SAMPLE).unwrap();
        let code: CodeTexts = serde_json::from_value(
            json!({ "screen": ["Save", "Save", ["{{count}} deal", "{{count}} deals"], "—"], "message": ["Try again."] }),
        )
        .unwrap();
        let all = screen_texts(Some(&def), &code);
        let of = |t: &str| {
            all.iter()
                .filter(|x| x.text == t)
                .collect::<Vec<&ScreenText>>()
        };
        assert_eq!(of("Save").len(), 1);
        assert_eq!(
            of("{{count}} deals")[0].one.as_deref(),
            Some("{{count}} deal")
        );
        assert!(of("—").is_empty(), "nothing to translate in it");
        let m = &def.modules[0];
        let name = of(&m.name)[0];
        assert!(
            name.uses
                .iter()
                .any(|u| u.place == m.id && u.kind == "module")
        );
        let f = &m.fields[0];
        let place = format!("{}.{}", m.id, f.key);
        assert!(of(&f.label)[0].uses.iter().any(|u| u.place == place));
        assert!(screen_texts(None, &CodeTexts::default()).is_empty());
    }
}
