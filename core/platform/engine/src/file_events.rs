//! What other portals hear about this portal's files (README "File events"): `<portal>.files.created` when one is
//! stored, `.updated` when a record takes it up or lets it go, `.deleted` when it is gone. Only what the file is and
//! where it hangs travels, never its bytes: `url` is this portal's own download address, behind its own sign-in.
//!
//! Files of `private` fields are never told about. Files stored before anyone listened are announced once by
//! [`announce`], and again when the Uploads portal asks (`uploads.sync-requests.created`).

use crate::def::{FieldType, Module};
use crate::events::{Envelope, OUTBOX};
use crate::files::{self, FileMeta};
use crate::records::Records;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::error::Error;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const SYNC: &str = "uploads.sync-requests.created";
/// The values of a file event. None of them is private.
pub(crate) const KEYS: [&str; 11] = [
    "name",
    "mime",
    "size",
    "width",
    "height",
    "module",
    "field",
    "record",
    "uploadedBy",
    "storedAt",
    "url",
];
/// How many stored files one round of [`announce`] tells about.
const ROUND: i64 = 200;
/// A file this young is told about by whoever stored it.
const SETTLE_MS: i64 = 60_000;

pub(crate) fn bindings(records: &Records) -> Option<String> {
    (records.def.id != "uploads").then(|| SYNC.to_owned())
}

/// Where a file hangs: a record's file field, or one of its image groups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub module: Option<String>,
    pub field: Option<String>,
    pub record: Option<String>,
}

impl Place {
    pub(crate) fn at(module: &str, field: &str, record: &str) -> Self {
        Self {
            module: Some(module.into()),
            field: Some(field.into()),
            record: Some(record.into()),
        }
    }
}

/// What is known of one stored file besides what records keep.
#[derive(Debug, Clone)]
struct Stored {
    meta: FileMeta,
    org: String,
    by: String,
    at: Option<String>,
    size: Option<(i64, i64)>,
}

impl Stored {
    fn from_doc(d: &Document) -> Option<Self> {
        let m = d.get_document("metadata").ok()?;
        let side = |k| m.get_i64(k).ok();
        Some(Self {
            meta: FileMeta::from_doc(d)?,
            org: m.get_str("orgId").ok()?.to_owned(),
            by: m.get_str("uploadedBy").unwrap_or_default().to_owned(),
            at: (d.get_datetime("uploadDate").ok()).and_then(|t| t.try_to_rfc3339_string().ok()),
            size: side("width").zip(side("height")),
        })
    }
}

async fn stored(records: &Records, org: &str, ids: &[String]) -> Result<Vec<Stored>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Document> = files::files_coll(&records.db)
        .find(doc! { "_id": { "$in": ids }, "metadata.orgId": org })
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().filter_map(Stored::from_doc).collect())
}

fn envelope(records: &Records, f: &Stored, action: &str, place: &Place, actor: &str) -> Envelope {
    let portal = &records.def.id;
    let (width, height) = f.size.unzip();
    let url = format!(
        "{}/api/o/{}/files/{}",
        crate::config::portal_url(portal),
        f.org,
        f.meta.id
    );
    Envelope::new(
        &format!("{portal}.files.{action}"),
        portal,
        &f.org,
        actor,
        0,
        json!({ "id": f.meta.id, "title": f.meta.name, "changed": [], "source": null, "values": {
            "name": f.meta.name, "mime": f.meta.mime, "size": f.meta.size, "width": width, "height": height,
            "module": place.module, "field": place.field, "record": place.record,
            "uploadedBy": f.by, "storedAt": f.at, "url": url,
        } }),
    )
}

async fn queue(records: &Records, ev: &Envelope) -> Result<(), Error> {
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}

async fn mark(records: &Records, id: &str) -> Result<(), Error> {
    files::files_coll(&records.db)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "metadata.announced": true } },
        )
        .await?;
    Ok(())
}

/// Tells that a file was stored, for the field it was uploaded for (if it said).
pub(crate) async fn created(
    records: &Records,
    org: &str,
    id: &str,
    place: &Place,
) -> Result<(), Error> {
    if !records.events {
        return Ok(());
    }
    if !hidden(records, place) {
        for f in stored(records, org, &[id.to_owned()]).await? {
            queue(records, &envelope(records, &f, "created", place, &f.by)).await?;
        }
    }
    // The place it is meant for stays known until a record takes it up (`file_checks`).
    files::files_coll(&records.db)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "metadata.announced": true, "metadata.module": &place.module, "metadata.field": &place.field } },
        )
        .await?;
    Ok(())
}

/// The place a file was uploaded for.
pub(crate) async fn meant_for(records: &Records, org: &str, id: &str) -> Result<Place, Error> {
    let found = files::files_coll(&records.db)
        .find_one(doc! { "_id": id, "metadata.orgId": org })
        .await?;
    let meta = found.as_ref().and_then(|d| d.get_document("metadata").ok());
    let text = |k| Some(meta?.get_str(k).ok()?.to_owned());
    Ok(Place {
        module: text("module"),
        field: text("field"),
        record: None,
    })
}

/// Is this the place of a file nobody outside hears about?
pub(crate) fn hidden(records: &Records, place: &Place) -> bool {
    let (Some(module), Some(field)) = (&place.module, &place.field) else {
        return false;
    };
    records
        .def
        .module(module)
        .and_then(|m| m.field(field))
        .is_some_and(|f| f.private)
}

/// Tells where files hang now: `None` for one that was let go.
pub(crate) async fn moved(records: &Records, org: &str, places: &[(String, Place)], actor: &str) {
    if !records.events || places.is_empty() {
        return;
    }
    let ids: Vec<String> = places.iter().map(|(id, _)| id.clone()).collect();
    let told = async {
        let known = stored(records, org, &ids).await?;
        for (id, place) in places {
            let Some(f) = known.iter().find(|f| f.meta.id == *id) else {
                continue;
            };
            // It went into a private field after it was told about: others forget it.
            let action = if hidden(records, place) {
                "deleted"
            } else {
                "updated"
            };
            let place = if action == "deleted" {
                &Place::default()
            } else {
                place
            };
            queue(records, &envelope(records, f, action, place, actor)).await?;
        }
        Ok::<(), Error>(())
    };
    // The record is saved; where its files hang is told again by the next sync.
    if let Err(e) = told.await {
        tracing::warn!(error = %e, "telling where files hang failed");
    }
}

/// Tells that files are gone for good.
pub(crate) async fn deleted(
    records: &Records,
    org: &str,
    id: &str,
    name: &str,
) -> Result<(), Error> {
    if !records.events {
        return Ok(());
    }
    let portal = &records.def.id;
    let ev = Envelope::new(
        &format!("{portal}.files.deleted"),
        portal,
        org,
        &format!("files@{portal}"),
        0,
        json!({ "id": id, "title": name, "changed": [], "source": null, "values": { "name": name } }),
    );
    queue(records, &ev).await
}

fn ids_in(value: Option<&Value>) -> HashSet<String> {
    let id = |v: &Value| v["id"].as_str().map(str::to_owned);
    match value {
        Some(Value::Array(all)) => all.iter().filter_map(id).collect(),
        Some(one) => id(one).into_iter().collect(),
        None => HashSet::new(),
    }
}

/// The files a write put on a record or took off it.
pub(crate) fn changes(
    module: &Module,
    record: &str,
    before: Option<&Map<String, Value>>,
    after: &Map<String, Value>,
) -> Vec<(String, Place)> {
    let mut out = Vec::new();
    let mut kept: HashSet<String> = HashSet::new();
    let mut gone: HashSet<String> = HashSet::new();
    for f in module.fields.iter().filter(|f| f.kind == FieldType::File) {
        let was = ids_in(before.and_then(|b| b.get(&f.key)));
        let now = ids_in(after.get(&f.key));
        for id in now.difference(&was) {
            out.push((id.clone(), Place::at(&module.id, &f.key, record)));
        }
        gone.extend(was.difference(&now).cloned());
        kept.extend(now);
    }
    out.extend(
        gone.into_iter()
            .filter(|id| !kept.contains(id))
            .map(|id| (id, Place::default())),
    );
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The record a file hangs on, if any.
pub(crate) async fn place_of(records: &Records, org: &str, id: &str) -> Result<Place, Error> {
    for m in &records.def_for(org).modules {
        for f in m.fields.iter().filter(|f| f.kind == FieldType::File) {
            let path = format!("values.{}.id", f.key);
            let held = records
                .coll(&m.id)
                .find_one(doc! { "orgId": org, path.as_str(): id })
                .projection(doc! { "_id": 1 })
                .await?;
            if let Some(record) = held.as_ref().and_then(|d| d.get_str("_id").ok()) {
                return Ok(Place::at(&m.id, &f.key, record));
            }
        }
    }
    let image = records
        .db
        .collection::<Document>(crate::media::MEDIA)
        .find_one(doc! { "orgId": org, "fileId": id })
        .await?;
    let text = |k| {
        image
            .as_ref()
            .and_then(|d| d.get_str(k).ok())
            .map(str::to_owned)
    };
    Ok(Place {
        module: text("module"),
        field: text("group"),
        record: text("record"),
    })
}

/// Tells about stored files nobody was told about yet, [`ROUND`] at a time. Answers how many it told about.
pub(crate) async fn announce(records: &Records) -> Result<usize, Error> {
    if !records.events {
        return Ok(0);
    }
    let settled = DateTime::from_millis(DateTime::now().timestamp_millis() - SETTLE_MS);
    let mut told = 0;
    loop {
        let rows: Vec<Document> = files::files_coll(&records.db)
            .find(doc! { "metadata.announced": { "$ne": true }, "uploadDate": { "$lt": settled } })
            .sort(doc! { "uploadDate": 1 })
            .limit(ROUND)
            .await?
            .try_collect()
            .await?;
        for row in &rows {
            if let Some(f) = Stored::from_doc(row) {
                let place = place_of(records, &f.org, &f.meta.id).await?;
                if !hidden(records, &place) {
                    queue(records, &envelope(records, &f, "created", &place, &f.by)).await?;
                    told += 1;
                }
            }
            if let Some(Bson::String(id)) = row.get("_id") {
                mark(records, id).await?;
            }
        }
        if rows.len() < usize::try_from(ROUND).unwrap_or(usize::MAX) {
            return Ok(told);
        }
    }
}

/// The Uploads portal asks an organization's portals to tell about their files again.
pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != SYNC || !records.events {
        return Ok(());
    }
    if let Some(only) = ev.data["values"]["portal"].as_str()
        && only != records.def.id
    {
        return Ok(());
    }
    files::files_coll(&records.db)
        .update_many(
            doc! { "metadata.orgId": &ev.org_id },
            doc! { "$unset": { "metadata.announced": "" } },
        )
        .await
        .map_err(|e| e.to_string())?;
    announce(records)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::PortalDef;

    #[test]
    fn tells_which_files_a_write_moved() {
        let mut def: Value = serde_json::from_str(crate::testdata::SAMPLE).unwrap();
        let fields = def["modules"][0]["fields"].as_array_mut().unwrap();
        fields.push(json!({ "key": "logo", "label": "Logo", "type": "file" }));
        fields
            .push(json!({ "key": "papers", "label": "Papers", "type": "file", "multiple": true }));
        let def = PortalDef::parse(&def.to_string()).unwrap();
        let m = &def.modules[0];
        let obj = |v: Value| v.as_object().cloned().unwrap();
        let first = obj(json!({ "logo": { "id": "a" }, "papers": [{ "id": "b" }, { "id": "c" }] }));
        let made = changes(m, "r1", None, &first);
        assert_eq!(made.len(), 3);
        assert_eq!(made[0], ("a".into(), Place::at(&m.id, "logo", "r1")));
        assert_eq!(made[2], ("c".into(), Place::at(&m.id, "papers", "r1")));
        assert!(changes(m, "r1", Some(&first), &first).is_empty());
        // a is let go, b moves to the other field, c stays.
        let next = obj(json!({ "logo": { "id": "b" }, "papers": [{ "id": "c" }] }));
        assert_eq!(
            changes(m, "r1", Some(&first), &next),
            [
                ("a".into(), Place::default()),
                ("b".into(), Place::at(&m.id, "logo", "r1"))
            ]
        );
    }
}
