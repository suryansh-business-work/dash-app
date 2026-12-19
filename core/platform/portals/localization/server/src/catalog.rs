//! Every English text the portals show. Each portal tells its own (`<portal>.screen-texts.snapshot`); the texts of
//! the shared screens and of the app launcher come with this portal (`ui-texts.json`, `core/platform/catalog`).
//!
//! Kept in `_l10n_catalog`, one document per portal, and read from memory. What an organization typed into its own
//! option lists is its own (`_l10n_org_texts`).

use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::i18n::{CodeTexts, ScreenText, screen_texts};
use portal_engine::records::Records;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, PoisonError, RwLock};

const CATALOG: &str = "_l10n_catalog";
const ORG_TEXTS: &str = "_l10n_org_texts";
/// Stands for the texts every portal shows: the shared screens and the app launcher.
pub const SHARED: &str = "shared";
const UI_TEXTS: &str = include_str!("ui-texts.json");
const APPS: &str = include_str!("../../../../catalog/apps.json");

/// Where a text stands.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Place {
    pub portal: String,
    /// `leads.stage`, `leads`; "" for the rest of the portal.
    pub place: String,
    pub kind: String,
}

/// One English text, wherever it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Names the text (a hash of it): the same text is the same entry in every portal.
    pub id: String,
    pub text: String,
    /// How it reads for one, when it counts something.
    pub one: Option<String>,
    pub places: Vec<Place>,
}

impl Entry {
    pub fn counts(&self) -> bool {
        self.one.is_some()
    }

    pub fn portals(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.places.iter().map(|p| p.portal.as_str()).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    pub fn in_portal(&self, portal: &str) -> bool {
        self.places.iter().any(|p| p.portal == portal)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Portal {
    pub id: String,
    pub name: String,
    pub texts: usize,
}

/// Sorted by text.
#[derive(Debug, Default)]
pub struct Catalog {
    pub entries: Vec<Arc<Entry>>,
    pub portals: Vec<Portal>,
    by_id: HashMap<String, usize>,
    /// Changes with the texts.
    pub rev: String,
}

pub fn id_of(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(10)
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Default)]
struct Builder(BTreeMap<String, Entry>);

impl Builder {
    fn add(&mut self, portal: &str, t: &ScreenText) {
        let e = self.0.entry(t.text.clone()).or_insert_with(|| Entry {
            id: id_of(&t.text),
            text: t.text.clone(),
            one: None,
            places: Vec::new(),
        });
        if e.one.is_none() {
            e.one.clone_from(&t.one);
        }
        e.places.extend(t.uses.iter().map(|u| Place {
            portal: portal.to_owned(),
            place: u.place.clone(),
            kind: u.kind.clone(),
        }));
    }

    fn build(self, portals: Vec<Portal>, rev: String) -> Catalog {
        let entries: Vec<Arc<Entry>> = self.0.into_values().map(Arc::new).collect();
        Catalog {
            by_id: entries
                .iter()
                .enumerate()
                .map(|(i, e)| (e.id.clone(), i))
                .collect(),
            entries,
            portals,
            rev,
        }
    }
}

/// "growth" → "Growth", as the app launcher heads its groups.
fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// The texts of the shared screens and the app launcher.
fn shared() -> Vec<ScreenText> {
    let code: CodeTexts = serde_json::from_str(UI_TEXTS).expect("ui-texts.json");
    let mut all = screen_texts(None, &code);
    let apps: Value = serde_json::from_str(APPS).expect("apps.json");
    let mut launcher = Vec::new();
    for app in apps["apps"].as_array().into_iter().flatten() {
        launcher.push(app["name"].as_str().unwrap_or_default().to_owned());
        launcher.push(app["summary"].as_str().unwrap_or_default().to_owned());
        launcher.push(title_case(app["group"].as_str().unwrap_or_default()));
    }
    launcher.sort();
    launcher.dedup();
    let known: Vec<String> = all.iter().map(|t| t.text.clone()).collect();
    all.extend(
        launcher
            .into_iter()
            .filter(|t| !known.contains(t))
            .map(|text| option(text, "menu")),
    );
    all
}

fn option(text: String, kind: &str) -> ScreenText {
    ScreenText {
        text,
        one: None,
        uses: vec![portal_engine::i18n::Use {
            place: String::new(),
            kind: kind.into(),
        }],
    }
}

impl Catalog {
    pub fn entry(&self, id: &str) -> Option<&Arc<Entry>> {
        self.by_id.get(id).map(|i| &self.entries[*i])
    }

    /// The text of an id people sent.
    pub fn known(&self, id: &str) -> ApiResult<&Arc<Entry>> {
        self.entry(id)
            .ok_or_else(|| ApiError::not_found("This text is no longer used."))
    }

    pub fn portal_ids(&self) -> Vec<String> {
        self.portals
            .iter()
            .filter(|p| p.id != SHARED)
            .map(|p| p.id.clone())
            .collect()
    }

    pub fn portal_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.portals
            .iter()
            .find(|p| p.id == id)
            .map_or(id, |p| p.name.as_str())
    }

    /// This catalog with the words `org` added to its option lists.
    fn with(&self, own: &[String]) -> Option<Self> {
        let new: Vec<&String> = own
            .iter()
            .filter(|t| self.entry(&id_of(t)).is_none())
            .collect();
        if new.is_empty() {
            return None;
        }
        let mut all = Builder(
            self.entries
                .iter()
                .map(|e| (e.text.clone(), e.as_ref().clone()))
                .collect(),
        );
        for text in new {
            all.add(SHARED, &option(text.clone(), "option"));
        }
        Some(all.build(self.portals.clone(), self.rev.clone()))
    }
}

/// The catalog in memory, read again when a portal told something new.
#[derive(Default)]
pub struct Cache(RwLock<Arc<Catalog>>);

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(CATALOG)
}

impl Cache {
    /// Every text, with the ones `org` made itself.
    pub async fn get(&self, records: &Records, org: &str) -> ApiResult<Arc<Catalog>> {
        let all = self.all(records).await?;
        let rows: Vec<Document> = records
            .db
            .collection::<Document>(ORG_TEXTS)
            .find(doc! { "orgId": org })
            .await?
            .try_collect()
            .await?;
        let own: Vec<String> = rows
            .iter()
            .filter_map(|r| r.get_array("labels").ok())
            .flatten()
            .filter_map(|l| l.as_str().map(str::to_owned))
            .collect();
        Ok(all.with(&own).map_or(all, Arc::new))
    }

    async fn all(&self, records: &Records) -> ApiResult<Arc<Catalog>> {
        let marks: Vec<Document> = coll(records)
            .find(doc! {})
            .projection(doc! { "hash": 1 })
            .sort(doc! { "_id": 1 })
            .await?
            .try_collect()
            .await?;
        let rev = id_of(&marks.iter().fold(String::new(), |all, m| {
            format!(
                "{all}{}:{};",
                m.get_str("_id").unwrap_or_default(),
                m.get_str("hash").unwrap_or_default()
            )
        }));
        let now = self
            .0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if now.rev == rev {
            return Ok(now);
        }
        let rows: Vec<Document> = coll(records)
            .find(doc! {})
            .sort(doc! { "name": 1 })
            .await?
            .try_collect()
            .await?;
        let mut all = Builder::default();
        let mut portals = Vec::new();
        let told = shared();
        portals.push(Portal {
            id: SHARED.into(),
            name: "Every portal".into(),
            texts: told.len(),
        });
        told.iter().for_each(|t| all.add(SHARED, t));
        for row in &rows {
            let texts: Vec<ScreenText> = serde_json::from_str(row.get_str("texts").unwrap_or("[]"))
                .map_err(|e| ApiError::internal(&e))?;
            let id = row.get_str("_id").unwrap_or_default();
            texts.iter().for_each(|t| all.add(id, t));
            portals.push(Portal {
                id: id.to_owned(),
                name: row.get_str("name").unwrap_or(id).to_owned(),
                texts: texts.len(),
            });
        }
        let new = Arc::new(all.build(portals, rev));
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = new.clone();
        Ok(new)
    }
}

/// Keeps what a portal told about its texts. Answers what it told before, when anything changed.
pub async fn told(records: &Records, ev: &Envelope) -> Result<Option<Vec<ScreenText>>, String> {
    let text = |k: &str| ev.data[k].as_str().unwrap_or_default();
    let texts: Vec<ScreenText> =
        serde_json::from_value(ev.data["texts"].clone()).map_err(|e| format!("bad texts: {e}"))?;
    let set = doc! {
        "name": text("title"), "hash": text("hash"), "at": &ev.occurred_at,
        "texts": serde_json::to_string(&texts).map_err(|e| e.to_string())?,
    };
    // An older word that comes late changes nothing, and the same texts are not news.
    let newer = doc! { "_id": &ev.source, "at": { "$lt": &ev.occurred_at }, "hash": { "$ne": text("hash") } };
    let done = coll(records)
        .find_one_and_update(newer, doc! { "$set": set })
        .upsert(true)
        .await;
    match done {
        Ok(before) => {
            let before = before.unwrap_or_default();
            let texts = before.get_str("texts").unwrap_or("[]");
            Ok(Some(serde_json::from_str(texts).unwrap_or_default()))
        }
        Err(e) if crate::languages::is_taken(&e) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Keeps the words an organization gave an option list.
pub async fn list_told(records: &Records, ev: &Envelope) -> Result<(), String> {
    let labels: Vec<&str> = ev.data["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o["label"].as_str())
        .map(str::trim)
        .filter(|l| l.chars().any(char::is_alphabetic))
        .collect();
    let list = ev.data["list"].as_str().unwrap_or_default();
    records
        .db
        .collection::<Document>(ORG_TEXTS)
        .update_one(
            doc! { "_id": format!("{}|{}|{list}", ev.org_id, ev.source) },
            doc! { "$set": { "orgId": &ev.org_id, "labels": labels } },
        )
        .upsert(true)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_texts_come_with_the_portal() {
        let all = shared();
        let has = |t: &str| all.iter().any(|x| x.text == t);
        assert!(all.len() > 500);
        for t in ["Sign out", "This record does not exist.", "CRM", "Growth"] {
            assert!(has(t), "{t}");
        }
        assert!(
            all.iter()
                .any(|t| t.one.as_deref() == Some("{{count}} event"))
        );
    }
}
