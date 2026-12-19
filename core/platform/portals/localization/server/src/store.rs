//! The translations of an organization (`_l10n_translations`) and everything that happened to them
//! (`_l10n_history`). English (`en`) holds the organization's own wording of the English texts.
//!
//! A translation is for a text wherever it stands (`place` ""), or for one portal, module or field (`crm`,
//! `crm/leads`, `crm/leads.stage`). `value` is the latest one; `live` is the approved one, which the portals show
//! until a newer one is approved.

use crate::catalog::{Catalog, Entry, SHARED};
use crate::check;
use crate::languages::{self, Settings};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::i18n::SOURCE;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub const TRANSLATIONS: &str = "_l10n_translations";
pub const HISTORY: &str = "_l10n_history";
/// The most texts one request approves, sends back or imports.
pub const BULK_MAX: usize = 500;

pub const REVIEW: &str = "review";
pub const APPROVED: &str = "approved";
pub const MISSING: &str = "missing";
/// Approved for words the organization changed since.
pub const OUTDATED: &str = "outdated";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Translation {
    #[serde(rename = "_id", skip_serializing)]
    pub id: String,
    pub locale: String,
    /// The [`Entry`] it translates.
    pub text: String,
    pub place: String,
    /// The newest translation: a text, or its plural forms.
    pub value: Value,
    /// The approved one the portals show.
    #[serde(default)]
    pub live: Option<Value>,
    /// How the English text read when this was written.
    pub said: String,
    /// `review` or `approved`.
    pub state: String,
    /// `person`, `ai`, `import` or `rename`.
    pub origin: String,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
}

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(TRANSLATIONS)
}

fn history(records: &Records) -> Collection<Document> {
    records.db.collection(HISTORY)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = |keys: Document| IndexModel::builder().keys(keys).build();
    coll(records)
        .create_indexes([
            index(doc! { "orgId": 1, "locale": 1 }),
            index(doc! { "text": 1 }),
        ])
        .await?;
    history(records)
        .create_index(index(doc! { "orgId": 1, "text": 1, "at": -1 }))
        .await?;
    Ok(())
}

fn read(row: Document) -> ApiResult<Translation> {
    bson::from_document(row).map_err(|e| ApiError::internal(&e))
}

async fn find(records: &Records, filter: Document) -> ApiResult<Vec<Translation>> {
    let rows: Vec<Document> = coll(records).find(filter).await?.try_collect().await?;
    rows.into_iter().map(read).collect()
}

/// Every translation of `org` into `locale`.
pub async fn of_locale(records: &Records, org: &str, locale: &str) -> ApiResult<Vec<Translation>> {
    find(records, doc! { "orgId": org, "locale": locale }).await
}

/// How the organization words its English texts now.
#[derive(Debug, Default)]
pub struct Wording(HashMap<String, Value>);

impl Wording {
    pub async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        Ok(Self(
            of_locale(records, org, SOURCE)
                .await?
                .into_iter()
                .filter(|t| t.place.is_empty())
                .filter_map(|t| Some((t.text, t.live?)))
                .collect(),
        ))
    }

    /// The text as the organization words it.
    pub fn of<'a>(&'a self, entry: &'a Entry) -> &'a str {
        self.0.get(&entry.id).map_or(&entry.text, check::reads)
    }
}

impl Translation {
    /// `review`, `approved` or `outdated`.
    pub fn state_now(&self, entry: &Entry, wording: &Wording) -> &'static str {
        if self.state != APPROVED {
            return REVIEW;
        }
        if self.locale != SOURCE && self.said != wording.of(entry) {
            return OUTDATED;
        }
        APPROVED
    }
}

/// How far a language is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub total: usize,
    pub approved: usize,
    pub review: usize,
    pub outdated: usize,
    pub missing: usize,
}

impl Coverage {
    pub fn add(&mut self, state: &str) {
        self.total += 1;
        match state {
            APPROVED => self.approved += 1,
            REVIEW => self.review += 1,
            OUTDATED => self.outdated += 1,
            _ => self.missing += 1,
        }
    }
}

/// The translations that are for a text wherever it stands, by text.
pub fn everywhere(rows: &[Translation]) -> HashMap<&str, &Translation> {
    rows.iter()
        .filter(|t| t.place.is_empty())
        .map(|t| (t.text.as_str(), t))
        .collect()
}

/// A translation to save.
#[derive(Debug, Clone)]
pub struct Change<'a> {
    pub locale: &'a str,
    pub entry: &'a Entry,
    pub place: &'a str,
    pub value: Value,
    pub origin: &'a str,
    pub approve: bool,
    /// The version that was read, when the writer saw one (0: there was none).
    pub version: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Saved {
    Done(Translation),
    /// It read like that already.
    Same(Translation),
}

impl Saved {
    pub fn translation(self) -> Translation {
        match self {
            Self::Done(t) | Self::Same(t) => t,
        }
    }
}

pub fn key(org: &str, locale: &str, text: &str, place: &str) -> String {
    format!("{org}|{locale}|{text}|{place}")
}

fn now() -> String {
    DateTime::now().try_to_rfc3339_string().unwrap_or_default()
}

/// One line of a text's history.
fn note(org: &str, by: &str, action: &str, t: &Translation, was: Option<&Value>) -> Document {
    doc! {
        "_id": uuid::Uuid::new_v4().simple().to_string(),
        "orgId": org, "text": &t.text, "locale": &t.locale, "place": &t.place, "action": action,
        "value": bson::to_bson(&t.value).unwrap_or(Bson::Null),
        "was": was.and_then(|w| bson::to_bson(w).ok()).unwrap_or(Bson::Null),
        "by": by, "at": DateTime::now(),
    }
}

/// The place is one the text stands in: its portal, the module or the field.
fn check_place(entry: &Entry, place: &str) -> ApiResult<()> {
    let (portal, inside) = place.split_once('/').unwrap_or((place, ""));
    let stands = |p: &crate::catalog::Place| {
        p.portal == portal
            && (inside.is_empty() || p.place == inside || p.place.split('.').next() == Some(inside))
    };
    if place.is_empty() || (portal != SHARED && entry.places.iter().any(stands)) {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "The text does not stand in that place.",
        ))
    }
}

fn changed(current: &Translation) -> ApiError {
    ApiError::conflict(json!(current))
}

fn invalid(why: String) -> ApiError {
    let mut errors = FieldErrors::new();
    errors.insert("value".into(), why);
    ApiError::invalid(errors)
}

/// Checks and saves a translation. Approved, it goes to the portals with the next publishing.
pub async fn save(
    records: &Records,
    org: &str,
    by: &str,
    wording: &Wording,
    c: Change<'_>,
) -> ApiResult<Saved> {
    check_place(c.entry, c.place)?;
    let value = check::check(&c.entry.text, c.entry.counts(), &c.value).map_err(invalid)?;
    let id = key(org, c.locale, &c.entry.id, c.place);
    let row = coll(records).find_one(doc! { "_id": &id }).await?;
    let current = row.map(read).transpose()?;
    if let (Some(seen), Some(t)) = (c.version, &current)
        && seen != t.version
    {
        return Err(changed(t));
    }
    let said = if c.locale == SOURCE {
        c.entry.text.as_str()
    } else {
        wording.of(c.entry)
    };
    if let Some(t) = &current
        && t.value == value
        && t.said == said
        && (t.state == APPROVED || !c.approve)
    {
        return Ok(Saved::Same(t.clone()));
    }
    let live = current.as_ref().and_then(|t| t.live.clone());
    let next = Translation {
        id: id.clone(),
        locale: c.locale.to_owned(),
        text: c.entry.id.clone(),
        place: c.place.to_owned(),
        live: if c.approve { Some(value.clone()) } else { live },
        value,
        said: said.to_owned(),
        state: if c.approve { APPROVED } else { REVIEW }.to_owned(),
        origin: c.origin.to_owned(),
        version: current.as_ref().map_or(1, |t| t.version + 1),
        updated_by: by.to_owned(),
        updated_at: now(),
    };
    let mut row = bson::to_document(&next).map_err(|e| ApiError::internal(&e))?;
    row.insert("orgId", org);
    let done = if let Some(t) = &current {
        coll(records)
            .update_one(
                doc! { "_id": &id, "version": t.version },
                doc! { "$set": row },
            )
            .await
            .map(|r| r.matched_count == 1)
    } else {
        row.insert("_id", &id);
        coll(records).insert_one(row).await.map(|_| true)
    };
    match done {
        Ok(true) => {}
        Err(e) if !languages::is_taken(&e) => return Err(e.into()),
        // Someone else was faster.
        _ => {
            let now = coll(records).find_one(doc! { "_id": &id }).await?;
            return Err(now.map(read).transpose()?.map_or_else(
                || ApiError::not_found("This translation was removed meanwhile."),
                |t| changed(&t),
            ));
        }
    }
    let action = if c.approve { "approved" } else { "saved" };
    let was = current.as_ref().map(|t| &t.value);
    history(records)
        .insert_one(note(org, by, action, &next, was))
        .await?;
    if c.approve {
        languages::mark(records, org).await?;
    }
    Ok(Saved::Done(next))
}

/// Removes a translation: the text reads as it does elsewhere, or in English.
pub async fn remove(
    records: &Records,
    org: &str,
    by: &str,
    locale: &str,
    text: &str,
    place: &str,
) -> ApiResult<()> {
    let id = key(org, locale, text, place);
    let row = coll(records)
        .find_one_and_delete(doc! { "_id": &id })
        .await?
        .ok_or_else(|| ApiError::not_found("There is no translation here."))?;
    let t = read(row)?;
    let line = note(org, by, "removed", &t, Some(&t.value));
    history(records).insert_one(line).await?;
    if t.live.is_some() {
        languages::mark(records, org).await?;
    }
    Ok(())
}

/// Approves the waiting translations of `ids` (texts) in `locale`, or sends them back: what was approved before
/// stays, the rest is missing again. Approving an outdated one says that it still fits. How many changed.
pub async fn review(
    records: &Records,
    org: &str,
    by: &str,
    catalog: &Catalog,
    locale: &str,
    ids: &[String],
    approve: bool,
) -> ApiResult<usize> {
    let wording = Wording::load(records, org).await?;
    let filter = doc! { "orgId": org, "locale": locale, "text": { "$in": ids } };
    let mut lines = Vec::new();
    for t in find(records, filter).await? {
        let Some(entry) = catalog.entry(&t.text) else {
            continue;
        };
        let state = t.state_now(entry, &wording);
        if state == APPROVED || (state == OUTDATED && !approve) {
            continue;
        }
        let same = doc! { "_id": &t.id, "version": t.version };
        let live = if approve {
            Some(&t.value)
        } else {
            t.live.as_ref()
        };
        let changed = if let Some(value) = live {
            let value = bson::to_bson(value).map_err(|e| ApiError::internal(&e))?;
            let mut set = doc! {
                "value": &value, "live": value, "state": APPROVED, "version": t.version + 1,
                "updatedBy": by, "updatedAt": now(),
            };
            if approve && locale != SOURCE {
                set.insert("said", wording.of(entry));
            }
            let res = coll(records).update_one(same, doc! { "$set": set }).await?;
            res.modified_count
        } else {
            coll(records).delete_one(same).await?.deleted_count
        };
        if changed == 1 {
            let action = if approve { "approved" } else { "sent back" };
            lines.push(note(org, by, action, &t, None));
        }
    }
    let done = lines.len();
    if done > 0 {
        history(records).insert_many(lines).await?;
        if approve {
            languages::mark(records, org).await?;
        }
    }
    Ok(done)
}

/// What happened to a text, newest first.
pub async fn history_of(
    records: &Records,
    org: &str,
    text: &str,
    locale: Option<&str>,
) -> ApiResult<Vec<Value>> {
    let mut filter = doc! { "orgId": org, "text": text };
    if let Some(l) = locale {
        filter.insert("locale", l);
    }
    let rows: Vec<Document> = history(records)
        .find(filter)
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(100)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let of = |k: &str| {
                r.get(k)
                    .cloned()
                    .map_or(Value::Null, Bson::into_relaxed_extjson)
            };
            let at = r.get_datetime("at").ok();
            json!({
                "id": of("_id"), "locale": of("locale"), "place": of("place"), "action": of("action"),
                "value": of("value"), "was": of("was"), "by": of("by"),
                "at": at.and_then(|d| d.try_to_rfc3339_string().ok()),
            })
        })
        .collect())
}

// ---- The glossary ----

/// A word with a rule: never translated, or always translated the same way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Term {
    pub term: String,
    pub keep: bool,
    /// Empty: in every language (only for words that stay).
    pub language: String,
    pub translation: String,
}

/// The words that count for `locale`, longest first.
pub async fn terms(records: &Records, org: &str, locale: &str) -> ApiResult<Vec<Term>> {
    let text = |v: &Map<String, Value>, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let mut all: Vec<Term> = records
        .all(org, "glossary", &Map::new())
        .await?
        .iter()
        .map(|r| Term {
            term: text(&r.values, "term"),
            keep: text(&r.values, "rule") == "keep",
            language: text(&r.values, "language"),
            translation: text(&r.values, "translation"),
        })
        .filter(|t| (t.keep && t.language.is_empty()) || t.language == locale)
        .collect();
    all.sort_by_key(|t| std::cmp::Reverse(t.term.len()));
    Ok(all)
}

/// What a translation misses of the glossary, for people to decide.
pub fn warnings(terms: &[Term], english: &str, value: &Value) -> Vec<String> {
    let reads = check::reads(value);
    terms
        .iter()
        .filter(|t| check::contains(english, &t.term))
        .filter_map(|t| {
            if t.keep {
                let kept = reads.contains(&t.term);
                return (!kept).then(|| format!("\"{}\" should stay as it is.", t.term));
            }
            let used = reads.to_lowercase().contains(&t.translation.to_lowercase());
            (!used).then(|| {
                format!(
                    "The glossary translates \"{}\" as \"{}\".",
                    t.term, t.translation
                )
            })
        })
        .collect()
}

// ---- Asking for texts ----

/// Which texts to show.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    /// The language's code, such as hi; `en` for the organization's own wording.
    pub language: String,
    /// Only texts of this portal (an id such as crm; `shared` for the ones every portal shows).
    pub portal: String,
    /// missing, review, approved or outdated.
    pub state: String,
    /// What the text is: menu, module, field, help, option, figure, chart, list, screen or message.
    pub kind: String,
    /// Words of the English text, its wording or its translation.
    pub q: String,
    /// From 1.
    pub page: usize,
    /// 10, 25, 50 or 100; 25 when left out.
    pub page_size: usize,
}

/// A text with its translation into one language.
pub struct Found {
    pub entry: Arc<Entry>,
    pub state: &'static str,
    pub translation: Option<Translation>,
    /// How many places read differently.
    pub places: usize,
}

/// Is the text one the organization translates: a shared one, or one of a portal it chose?
pub fn covered(settings: &Settings, entry: &Entry) -> bool {
    entry
        .places
        .iter()
        .any(|p| p.portal == SHARED || settings.covers(&p.portal))
}

/// The texts of `query` (all pages), and how many of them are in each state before one state is asked for.
pub async fn search(
    records: &Records,
    org: &str,
    catalog: &Catalog,
    settings: &Settings,
    query: &Query,
) -> ApiResult<(Vec<Found>, Coverage, Wording)> {
    if query.language != SOURCE && settings.language(&query.language).is_none() {
        return Err(ApiError::not_found("Add this language first."));
    }
    let wording = Wording::load(records, org).await?;
    let rows = of_locale(records, org, &query.language).await?;
    let mut special: HashMap<&str, usize> = HashMap::new();
    for t in rows.iter().filter(|t| !t.place.is_empty()) {
        *special.entry(&t.text).or_default() += 1;
    }
    let known = everywhere(&rows);
    let q = query.q.trim().to_lowercase();
    let mut counts = Coverage::default();
    let mut out = Vec::new();
    for entry in &catalog.entries {
        let here = if query.portal.is_empty() {
            covered(settings, entry)
        } else {
            entry.in_portal(&query.portal)
        };
        let of_kind = query.kind.is_empty() || entry.places.iter().any(|p| p.kind == query.kind);
        if !here || !of_kind {
            continue;
        }
        let t = known.get(entry.id.as_str()).copied();
        let mut words = [entry.text.as_str(), wording.of(entry)]
            .into_iter()
            .chain(t.map(|t| check::reads(&t.value)));
        if !q.is_empty() && !words.any(|s| s.to_lowercase().contains(&q)) {
            continue;
        }
        let state = t.map_or(MISSING, |t| t.state_now(entry, &wording));
        counts.add(state);
        if query.state.is_empty() || query.state == state {
            out.push(Found {
                entry: entry.clone(),
                state,
                translation: t.cloned(),
                places: special.get(entry.id.as_str()).copied().unwrap_or(0),
            });
        }
    }
    Ok((out, counts, wording))
}

fn found_json(f: &Found, wording: &Wording) -> Value {
    let e = &f.entry;
    let mut kinds: Vec<&str> = e.places.iter().map(|p| p.kind.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let said = wording.of(e);
    json!({
        "id": e.id, "text": e.text, "one": e.one, "wording": (said != e.text).then_some(said),
        "portals": e.portals(), "kinds": kinds, "state": f.state, "places": f.places,
        "translation": f.translation,
    })
}

/// A page of texts.
pub async fn page(
    records: &Records,
    org: &str,
    catalog: &Catalog,
    settings: &Settings,
    query: &Query,
) -> ApiResult<Value> {
    let size = match query.page_size {
        0 => 25,
        n if [10, 25, 50, 100].contains(&n) => n,
        _ => return Err(ApiError::bad_request("pageSize must be 10, 25, 50 or 100.")),
    };
    let page = query.page.max(1);
    let (all, counts, wording) = search(records, org, catalog, settings, query).await?;
    let items: Vec<Value> = all
        .iter()
        .skip((page - 1).saturating_mul(size))
        .take(size)
        .map(|f| found_json(f, &wording))
        .collect();
    Ok(
        json!({ "items": items, "total": all.len(), "page": page, "pageSize": size, "counts": counts }),
    )
}

/// One text in every language, with where it stands.
pub async fn one(
    records: &Records,
    org: &str,
    catalog: &Catalog,
    settings: &Settings,
    id: &str,
) -> ApiResult<Value> {
    let entry = catalog.known(id)?;
    let wording = Wording::load(records, org).await?;
    let mut translations = Vec::new();
    for t in find(records, doc! { "orgId": org, "text": id }).await? {
        if t.locale != SOURCE && settings.language(&t.locale).is_none() {
            continue;
        }
        let mut row = json!(t);
        row["state"] = json!(t.state_now(entry, &wording));
        translations.push(row);
    }
    let mut glossary: Vec<Term> = Vec::new();
    for l in settings.targets() {
        for t in terms(records, org, &l.code).await? {
            if check::contains(&entry.text, &t.term) && !glossary.contains(&t) {
                glossary.push(t);
            }
        }
    }
    let places: Vec<Value> = entry
        .places
        .iter()
        .map(|p| {
            json!({ "portal": p.portal, "portalName": catalog.portal_name(&p.portal), "place": p.place, "kind": p.kind })
        })
        .collect();
    Ok(json!({
        "id": entry.id, "text": entry.text, "one": entry.one, "wording": wording.of(entry),
        "names": check::names(&entry.text), "places": places, "translations": translations, "glossary": glossary,
    }))
}

// ---- Import ----

/// A row of a file: the text by its id or its English words.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub english: String,
    #[serde(default)]
    pub place: String,
    pub value: Value,
}

/// Saves the rows of a file. A row that cannot be saved is answered with why; the others are saved.
pub async fn import(
    records: &Records,
    org: &str,
    by: &str,
    catalog: &Catalog,
    locale: &str,
    rows: &[Row],
    approve: bool,
) -> ApiResult<Value> {
    let wording = Wording::load(records, org).await?;
    let (mut saved, mut same, mut failed) = (0, 0, Vec::new());
    for (i, row) in rows.iter().enumerate() {
        let id = if row.id.is_empty() {
            crate::catalog::id_of(row.english.trim())
        } else {
            row.id.clone()
        };
        let outcome = if let Some(entry) = catalog.entry(&id) {
            let change = Change {
                locale,
                entry,
                place: row.place.trim(),
                value: row.value.clone(),
                origin: "import",
                approve,
                version: None,
            };
            save(records, org, by, &wording, change)
                .await
                .map_err(|e| why(&e))
        } else {
            Err("No portal shows this text.".to_owned())
        };
        match outcome {
            Ok(Saved::Done(_)) => saved += 1,
            Ok(Saved::Same(_)) => same += 1,
            Err(error) => failed.push(json!({ "row": i, "error": error })),
        }
    }
    Ok(json!({ "saved": saved, "same": same, "failed": failed }))
}

/// What was wrong, in one sentence.
pub fn why(e: &ApiError) -> String {
    e.extra
        .as_ref()
        .filter(|(k, _)| *k == "fields")
        .and_then(|(_, f)| f["value"].as_str())
        .unwrap_or(&e.message)
        .to_owned()
}
