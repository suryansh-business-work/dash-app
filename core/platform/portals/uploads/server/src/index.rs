//! The files of every other portal, told by their events (`<portal>.files.created|updated|deleted`): what a file is and
//! which record it hangs on, never its bytes. A portal may tell about a file more than once and events may arrive out
//! of order, so a row is kept per portal and file and only a newer word changes it. Deleted ones stay a while, marked.
//!
//! Files in fields a portal keeps private are never told about, so they are not here.

use crate::model::{FileRow, LIBRARY, kind_of};
use crate::store::{self, Entry};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use portal_engine::values::is_id;
use serde_json::{Value, json};

pub const BINDING: &str = "*.files.*";

/// Asks the other portals to tell about their files again: all of them, or one.
pub async fn ask(records: &Records, org: &str, portal: Option<&str>, by: &str) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let id = store::new_id();
    let ev = Envelope::new(
        "uploads.sync-requests.created",
        LIBRARY,
        org,
        by,
        0,
        json!({ "id": id, "title": "Sync files", "values": { "portal": portal }, "changed": [], "source": null }),
    );
    store::coll(&records.db, OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}

fn text(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().map(str::to_owned)
}

/// What changed in the words about a file, for its history.
fn changes(old: Option<&FileRow>, new: &FileRow) -> Vec<(&'static str, Option<String>)> {
    let Some(old) = old else {
        return vec![("uploaded", None)];
    };
    let mut out = Vec::new();
    if old.deleted_at.is_some() {
        out.push(("restored", None));
    }
    if old.name != new.name {
        out.push(("renamed", Some(format!("{} → {}", old.name, new.name))));
    }
    if (&old.module, &old.record) != (&new.module, &new.record) {
        out.push(match &new.module {
            Some(m) => ("linked", Some(m.clone())),
            None => ("unlinked", old.module.clone()),
        });
    }
    out
}

/// Keeps what an event says about another portal's file.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(action) = ev.kind.strip_prefix(&format!("{}.files.", ev.source)) else {
        return Ok(());
    };
    if ev.source == LIBRARY || !["created", "updated", "deleted"].contains(&action) {
        return Ok(());
    }
    let Some(file) = ev.data["id"].as_str().filter(|id| is_id(id)) else {
        return Err("the file's id is missing".into());
    };
    let at = DateTime::parse_rfc3339_str(&ev.occurred_at).map_err(|e| e.to_string())?;
    apply(records, ev, action, file, at)
        .await
        .map_err(|e| e.message)
}

async fn apply(
    records: &Records,
    ev: &Envelope,
    action: &str,
    file: &str,
    at: DateTime,
) -> ApiResult<()> {
    let files = store::files(&records.db);
    let (org, db) = (ev.org_id.as_str(), &records.db);
    let id = format!("{}-{file}", ev.source);
    let old = files.find_one(doc! { "_id": &id, "org": org }).await?;
    if old
        .as_ref()
        .and_then(|o| o.told_at)
        .is_some_and(|told| told > at)
    {
        return Ok(());
    }
    if action == "deleted" {
        let Some(old) = old.filter(|o| o.deleted_at.is_none()) else {
            return Ok(());
        };
        let set = doc! { "deletedAt": at, "deletedBy": &ev.actor, "toldAt": at, "updatedAt": at };
        files
            .update_one(doc! { "_id": &old.id, "org": org }, doc! { "$set": set })
            .await?;
        let mut e = Entry::new("deleted", &ev.actor);
        e.at = Some(at);
        return store::note(db, org, &old.id, e).await;
    }
    let v = &ev.data["values"];
    let name = text(v, "name")
        .or_else(|| text(&ev.data, "title"))
        .unwrap_or_else(|| "file".into());
    let mime = text(v, "mime").unwrap_or_else(|| "application/octet-stream".into());
    let owner = text(v, "uploadedBy").unwrap_or_else(|| ev.actor.clone());
    let created = old.as_ref().map_or(at, |o| o.created_at);
    let new = FileRow {
        id: id.clone(),
        org: org.into(),
        portal: ev.source.clone(),
        name_key: name.to_lowercase(),
        name,
        kind: kind_of(&mime).into(),
        mime,
        size: v["size"].as_i64().unwrap_or(0),
        width: v["width"].as_i64(),
        height: v["height"].as_i64(),
        sha256: None,
        blob: None,
        version: 1,
        versions: Vec::new(),
        bytes_at: created,
        bytes_by: owner.clone(),
        rev: 1,
        folder: None,
        visibility: "team".into(),
        public_key: None,
        public_until: None,
        public_opens: 0,
        note: None,
        owner,
        sender: None,
        source: "portal".into(),
        link: None,
        module: text(v, "module"),
        field: text(v, "field"),
        record: text(v, "record"),
        url: text(v, "url").filter(|u| u.starts_with("https://") || u.starts_with("http://")),
        created_at: created,
        updated_at: at,
        told_at: Some(at),
        deleted_at: None,
        deleted_by: None,
        delete_reason: None,
        downloads: 0,
        drive: None,
    };
    files
        .replace_one(doc! { "_id": &id, "org": org }, &new)
        .upsert(true)
        .await?;
    for (action, detail) in changes(old.as_ref(), &new) {
        let by = if action == "uploaded" {
            &new.owner
        } else {
            &ev.actor
        };
        let mut e = Entry::new(action, by);
        e.detail = detail;
        e.at = Some(at);
        store::note(db, org, &id, e).await?;
    }
    Ok(())
}
