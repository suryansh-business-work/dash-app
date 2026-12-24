//! The assistant: a person asks in their own words and gets an answer from the organization's articles and from the
//! portal's own tools, run as that person. Around it is what an organization needs to trust it: who may use what,
//! a guard against messages that try to take it over, changes that wait for the person's yes, a sealed audit, and
//! reports that show managers how it goes without showing them what people wrote.
//!
//! - a question goes through [`turn`]: access, daily count, guard, answer, record;
//! - everything that is not written by a manager (articles, records, memory, tool results) reaches the model as data
//!   between marks it cannot close, and is read by the [`guard`] first;
//! - a tool that changes something only writes a proposal ([`actions`]); the person it is for says yes or no.

pub mod access;
pub mod actions;
pub mod alerts;
pub mod audit;
pub mod chats;
pub mod context;
pub mod count;
pub mod documents;
pub mod feedback;
pub mod files;
pub mod guard;
pub mod handover;
pub mod help;
pub mod knowledge;
pub mod log;
pub mod mcp;
pub mod memory;
pub mod people;
pub mod report;
pub mod routes;
pub mod settings;
pub mod tools;
pub mod turn;

use crate::calls::expiring;
use crate::desk::Desk;
use crate::util::iso;
use mongodb::bson::{Document, doc, oid::ObjectId};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Cursor, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

pub const CHATS: &str = "_assistant_chats";
pub const MESSAGES: &str = "_assistant_messages";
pub const ARTICLES: &str = "_assistant_articles";
pub const ARTICLE_VERSIONS: &str = "_assistant_article_versions";
pub const BLOCKS: &str = "_assistant_blocks";
pub const MEMORY: &str = "_assistant_memory";
pub const PEOPLE: &str = "_assistant_people";
pub const COUNTS: &str = "_assistant_counts";
pub const ACTIONS: &str = "_assistant_actions";
pub const SETTINGS: &str = "_assistant_settings";
pub const AUDIT: &str = "_assistant_audit";
pub const AUDIT_HEADS: &str = "_assistant_audit_heads";
pub const DISMISSED: &str = "_assistant_dismissed";

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let plain = |keys: Document| IndexModel::builder().keys(keys).build();
    let named = |keys: Document, options: IndexOptions| {
        IndexModel::builder().keys(keys).options(options).build()
    };
    let thinking = IndexOptions::builder()
        .name("one-answer-at-a-time".to_owned())
        .unique(true)
        .partial_filter_expression(doc! { "status": turn::THINKING })
        .build();
    // Every language alike: no words are left out and none are cut to a stem.
    let words = IndexOptions::builder()
        .name("words".to_owned())
        .default_language("none".to_owned())
        .language_override("textLanguage".to_owned())
        .weights(doc! { "title": 8, "tags": 4, "body": 1 })
        .build();
    let text = doc! { "org": 1, "title": "text", "tags": "text", "body": "text" };
    let sets = [
        (
            CHATS,
            vec![plain(doc! { "org": 1, "updatedAt": -1 }), expiring()],
        ),
        (
            MESSAGES,
            vec![
                plain(doc! { "org": 1, "askedAt": -1 }),
                plain(doc! { "org": 1, "person": 1, "askedAt": -1 }),
                named(doc! { "chat": 1 }, thinking),
                plain(doc! { "chat": 1, "askedAt": 1 }),
                expiring(),
            ],
        ),
        (ARTICLES, vec![named(text, words)]),
        (
            ARTICLE_VERSIONS,
            vec![plain(doc! { "article": 1, "version": -1 })],
        ),
        (BLOCKS, vec![plain(doc! { "org": 1, "priority": -1 })]),
        (MEMORY, vec![plain(doc! { "org": 1, "person": 1, "at": 1 })]),
        (PEOPLE, vec![plain(doc! { "org": 1, "email": 1 })]),
        (
            files::FILES,
            vec![
                plain(doc! { "org": 1, "chat": 1, "askedAt": -1 }),
                expiring(),
            ],
        ),
        (COUNTS, vec![expiring()]),
        (
            ACTIONS,
            vec![plain(doc! { "org": 1, "message": 1 }), expiring()],
        ),
        (
            AUDIT,
            vec![
                plain(doc! { "org": 1, "seq": -1 }),
                plain(doc! { "org": 1, "person": 1, "at": -1 }),
            ],
        ),
        (DISMISSED, vec![expiring()]),
    ];
    for (name, indexes) in sets {
        records
            .db
            .collection::<Document>(name)
            .create_indexes(indexes)
            .await?;
    }
    Ok(())
}

/// A new id for something of the assistant's own.
pub fn new_id() -> String {
    ObjectId::new().to_hex()
}

/// Everything a search found.
pub async fn read<T: DeserializeOwned>(mut rows: Cursor<T>) -> ApiResult<Vec<T>> {
    let mut out = Vec::new();
    while rows.advance().await? {
        out.push(rows.deserialize_current()?);
    }
    Ok(out)
}

/// A stored thing as the pages read it: `_id` is `id`, moments are ISO 8601, and whose it is stays here.
pub fn shown<T: Serialize>(thing: &T) -> Value {
    let mut v = serde_json::to_value(thing).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        if let Some(id) = o.remove("_id") {
            o.insert("id".into(), id);
        }
        for key in ["org", "expireAt"] {
            o.remove(key);
        }
        for (key, value) in o
            .iter_mut()
            .filter(|(k, _)| *k == "at" || k.ends_with("At"))
        {
            if let Some(ms) = value.as_i64() {
                *value = if key != "at" && ms == 0 {
                    Value::Null
                } else {
                    iso(ms).into()
                };
            }
        }
    }
    v
}

pub fn all_shown<T: Serialize>(things: &[T]) -> Vec<Value> {
    things.iter().map(shown).collect()
}

/// At most `max` characters, trimmed.
pub fn short(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

impl Desk {
    pub fn store<T: Send + Sync>(&self, name: &str) -> Collection<T> {
        self.records.db.collection(name)
    }

    /// The thing with this id, in this organization.
    pub fn named(&self, id: &str) -> Document {
        doc! { "_id": id, "org": &self.org }
    }

    /// What belongs to the person at the desk.
    pub fn mine(&self) -> Document {
        doc! { "org": &self.org, "person": &self.email }
    }

    pub fn role(&self) -> &'static str {
        if self.manages { "manager" } else { "member" }
    }
}
