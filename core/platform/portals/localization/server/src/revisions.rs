//! English texts that were reworded in code. A text is named by its words, so a new wording is a new text: without
//! this an organization's own wording and its translations of the old one would be lost. They move to the new text:
//! the organization's words stay as they are, and its translations are outdated until someone checks them. Whoever
//! never changed the text reads the new one.
//!
//! A text at a place (a field's label, a module's name) is recognised by its place when the portal tells its texts.
//! For the others, texts of the pages and messages, the old and the new wording are written in `revisions.json`.
//! What was moved is not there any more, so entries of that file do no harm later.

use crate::catalog::{Catalog, id_of};
use crate::check;
use crate::languages::is_taken;
use crate::store::{self, HISTORY, TRANSLATIONS, Translation};
use futures::TryStreamExt;
use mongodb::bson::{self, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::i18n::ScreenText;
use portal_engine::records::Records;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const WRITTEN: &str = include_str!("revisions.json");

/// One text that reads differently now.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub was: String,
    pub now: String,
}

/// The revisions written by hand.
pub fn written() -> Vec<Revision> {
    serde_json::from_str(WRITTEN).expect("revisions.json")
}

/// What a portal reworded: at one place, one text of a kind went and one came. The options of a list are left out,
/// one option instead of another is seldom the same thing.
pub fn reworded(before: &[ScreenText], after: &[ScreenText]) -> Vec<Revision> {
    type Places<'a> = BTreeMap<(&'a str, &'a str), BTreeSet<&'a str>>;
    fn places(texts: &[ScreenText]) -> Places<'_> {
        let mut out = Places::new();
        for t in texts {
            for u in &t.uses {
                if !u.place.is_empty() && u.kind != "option" {
                    let at = (u.place.as_str(), u.kind.as_str());
                    out.entry(at).or_default().insert(&t.text);
                }
            }
        }
        out
    }
    let (old, new) = (places(before), places(after));
    let mut out: Vec<Revision> = Vec::new();
    for (at, was) in &old {
        let Some(now) = new.get(at) else { continue };
        let gone: Vec<&&str> = was.difference(now).collect();
        let came: Vec<&&str> = now.difference(was).collect();
        if let ([was], [now]) = (&gone[..], &came[..]) {
            let one = Revision {
                was: (**was).to_owned(),
                now: (**now).to_owned(),
            };
            if !out.contains(&one) {
                out.push(one);
            }
        }
    }
    out
}

/// Moves what organizations wrote for the old texts to the new ones. A text that still stands somewhere keeps what
/// it has, and so does a new text that somebody wrote for already. How many moved.
pub async fn carry(
    records: &Records,
    catalog: &Catalog,
    revisions: &[Revision],
) -> ApiResult<usize> {
    let next: HashMap<String, &str> = revisions
        .iter()
        .map(|r| (id_of(&r.was), r.now.as_str()))
        .filter(|(was, now)| catalog.entry(was).is_none() && catalog.entry(&id_of(now)).is_some())
        .collect();
    if next.is_empty() {
        return Ok(0);
    }
    let olds: Vec<&String> = next.keys().collect();
    let all = records.db.collection::<Document>(TRANSLATIONS);
    let rows: Vec<Document> = all
        .find(doc! { "text": { "$in": olds } })
        .await?
        .try_collect()
        .await?;
    let mut moved = 0;
    for row in rows {
        let org = row.get_str("orgId").unwrap_or_default().to_owned();
        let old: Translation = bson::from_document(row).map_err(|e| ApiError::internal(&e))?;
        let Some(entry) = next.get(&old.text).and_then(|t| catalog.entry(&id_of(t))) else {
            continue;
        };
        let fits = |v| check::check(&entry.text, entry.counts(), v).ok();
        // Other placeholders or plural forms: it would show wrongly, so it waits with the old text.
        let Some(value) = fits(&old.value) else {
            continue;
        };
        let new = Translation {
            id: store::key(&org, &old.locale, &entry.id, &old.place),
            text: entry.id.clone(),
            value,
            live: old.live.as_ref().and_then(fits),
            version: old.version + 1,
            ..old.clone()
        };
        let mut row = bson::to_document(&new).map_err(|e| ApiError::internal(&e))?;
        row.insert("_id", &new.id);
        row.insert("orgId", &org);
        match all.insert_one(row).await {
            Ok(_) => moved += 1,
            Err(e) if is_taken(&e) => {}
            Err(e) => return Err(e.into()),
        }
        // Last, so a stop half way is repeated the next time.
        records
            .db
            .collection::<Document>(HISTORY)
            .update_many(
                doc! { "orgId": &org, "text": &old.text, "locale": &old.locale, "place": &old.place },
                doc! { "$set": { "text": &new.text } },
            )
            .await?;
        all.delete_one(doc! { "_id": &old.id }).await?;
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_text_is_recognised_by_its_place() {
        let texts = |v| serde_json::from_value::<Vec<ScreenText>>(v).unwrap();
        let at = |text: &str, place: &str, kind: &str| json!({ "text": text, "uses": [{ "place": place, "kind": kind }] });
        let before = texts(json!([
            at("Owner", "leads.owner", "field"),
            at("Who looks after it.", "leads.owner", "help"),
            at("New", "leads.stage", "option"),
            at("Save it", "", "screen"),
            at("Phone", "leads.phone", "field"),
            at("Leads", "leads", "module"),
            at("Lead", "leads", "module"),
        ]));
        let after = texts(json!([
            at("Assignee", "leads.owner", "field"),
            at("Who looks after it.", "leads.owner", "help"),
            at("Fresh", "leads.stage", "option"),
            at("Keep it", "", "screen"),
            at("Enquiries", "leads", "module"),
            at("Enquiry", "leads", "module"),
        ]));
        assert_eq!(
            reworded(&before, &after),
            [Revision {
                was: "Owner".into(),
                now: "Assignee".into()
            }]
        );
        assert!(reworded(&before, &before).is_empty());
    }

    #[test]
    fn the_written_ones_say_something_new() {
        for r in written() {
            assert!(r.was != r.now && !r.now.trim().is_empty(), "{r:?}");
        }
    }
}
