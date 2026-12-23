//! Writes and reads the Workflows portal asks for (README "Record actions"). A workflow step that creates, changes,
//! deletes or restores a record, or reads one or a few, travels as `workflows.record-actions.created`; the portal named
//! in it makes the write under its own rules and answers `<portal>.record-action-results.created`, whose `source` is `workflows.record-actions:<id>`.
//!
//! The write is made for the person the workflow runs as, with that person's access in this portal: they must be able
//! to open it, a plain member changes only their own records of an owned module, and modules that only the portal's own
//! actions change stay closed. A refused write is an answer (`failed`), never a lost event.

use crate::auth::User;
use crate::catalog::catalog;
use crate::error::{ApiError, ApiResult};
use crate::events::{Envelope, MAX_HOPS, OUTBOX};
use crate::extension::{Draft, Via, WriteKind};
use crate::records::{Actor, ListQuery, Outcome, RecordView, Records};
use crate::tenancy;
use mongodb::bson::Document;
use serde_json::{Map, Value, json};

const REQUESTED: &str = "workflows.record-actions.created";
const TRIES: usize = 3;
/// How many records one "find" brings back.
const FOUND: i64 = 10;

pub(crate) fn bindings(records: &Records) -> Option<String> {
    (records.def.id != "workflows").then(|| REQUESTED.to_owned())
}

/// What a write left: the record before (null when created) and after, without the fields marked `private`.
struct Written {
    record: String,
    before: Value,
    after: Value,
}

pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let v = &ev.data["values"];
    if ev.kind != REQUESTED || v["portal"] != json!(records.def.id) {
        return Ok(());
    }
    let id = ev.data["id"]
        .as_str()
        .ok_or("record action without an id")?;
    let source = format!("workflows.record-actions:{id}");
    let actor = Actor {
        email: v["person"].as_str().unwrap_or_default().to_owned(),
        hops: ev.hops + 1,
    };
    let values = match run(records, &ev.org_id, v, &source, &actor).await {
        Ok(w) => {
            json!({ "status": "done", "record": w.record, "before": w.before, "after": w.after, "error": null })
        }
        Err(e) => {
            json!({ "status": "failed", "record": v["record"], "before": null, "after": null, "error": explain(&e) })
        }
    };
    let portal = &records.def.id;
    let answer = Envelope::new(
        &format!("{portal}.record-action-results.created"),
        portal,
        &ev.org_id,
        &actor.email,
        actor.hops,
        json!({ "id": uuid::Uuid::new_v4().simple().to_string(), "title": ev.data["title"], "values": values,
            "changed": [], "source": source }),
    );
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(answer.outbox_doc())
        .await
        .map_err(|e| e.to_string())?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// The message with what each field needs, for the workflow's run log.
fn explain(e: &ApiError) -> String {
    let fields: Vec<String> = match &e.extra {
        Some(("fields", Value::Object(f))) => f
            .iter()
            .map(|(k, why)| format!("{k}: {}", why.as_str().unwrap_or_default()))
            .collect(),
        _ => Vec::new(),
    };
    if fields.is_empty() {
        e.message.clone()
    } else {
        format!("{} ({})", e.message, fields.join("; "))
    }
}

async fn run(
    records: &Records,
    org: &str,
    v: &Value,
    source: &str,
    actor: &Actor,
) -> ApiResult<Written> {
    if actor.hops > MAX_HOPS {
        return Err(ApiError::bad_request(
            "Stopped: too many workflows started each other.",
        ));
    }
    let module = v["module"].as_str().unwrap_or_default();
    let set = v["values"].as_object().cloned().unwrap_or_default();
    let owner = allowed(records, org, module, v, actor).await?;
    crate::http::generic_write(records, module)?;
    let shown = |r: &RecordView| Value::Object(records.shareable(module, &r.values));
    match v["action"].as_str() {
        Some("create") => {
            // The same request delivered twice makes one record.
            if let Some(made) = records.find_by_source(org, module, source).await? {
                return Ok(Written {
                    record: made.id.clone(),
                    before: Value::Null,
                    after: shown(&made),
                });
            }
            let set = prepared(records, org, module, None, set, owner.as_ref(), actor).await?;
            let made = records
                .create(org, module, &set, Some(source.to_owned()), actor)
                .await?;
            Ok(Written {
                record: made.id.clone(),
                before: Value::Null,
                after: shown(&made),
            })
        }
        Some("delete" | "restore") => {
            let id = v["record"].as_str().unwrap_or_default();
            let delete = v["action"] == json!("delete");
            let m = records.module(module)?;
            let current = records
                .get(org, module, id)
                .await?
                .filter(|r| r.deleted_at.is_none() == delete)
                .filter(|r| Records::owns(m, owner.as_ref().map(|(_, e)| e.as_str()), r))
                .ok_or_else(|| ApiError::not_found("This record does not exist."))?;
            let before = shown(&current);
            let kind = if delete {
                WriteKind::Delete
            } else {
                WriteKind::Restore
            };
            records
                .prepare(Draft {
                    org: org.to_owned(),
                    module: module.to_owned(),
                    via: Via::Workflow,
                    kind,
                    actor: actor.email.clone(),
                    values: current.values.clone(),
                    current: Some(current),
                })
                .await?;
            match records
                .set_deleted(org, module, id, delete, None, actor)
                .await?
            {
                Outcome::Done(after) => Ok(Written {
                    record: after.id.clone(),
                    before,
                    after: if delete { Value::Null } else { shown(&after) },
                }),
                _ => Err(ApiError::bad_request(
                    "The record keeps changing. Run the workflow again.",
                )),
            }
        }
        Some("get") => {
            let id = v["record"].as_str().unwrap_or_default();
            let m = records.module(module)?;
            let found = records
                .get(org, module, id)
                .await?
                .filter(|r| r.deleted_at.is_none())
                .filter(|r| Records::owns(m, owner.as_ref().map(|(_, e)| e.as_str()), r))
                .ok_or_else(|| ApiError::not_found("This record does not exist."))?;
            Ok(Written {
                record: found.id.clone(),
                before: Value::Null,
                after: shown(&found),
            })
        }
        Some("find") => {
            let q = ListQuery {
                q: v["search"].as_str().map(str::to_owned),
                page: 1,
                page_size: FOUND,
                filters: set
                    .iter()
                    .map(|(k, x)| {
                        (
                            k.clone(),
                            x.as_str().map_or_else(|| x.to_string(), str::to_owned),
                        )
                    })
                    .collect(),
                owner: owner.as_ref().map(|(_, e)| e.clone()),
                shareable: true,
                ..ListQuery::default()
            };
            let (found, total) = records.list(org, module, &q).await?;
            let items: Vec<Value> = found
                .iter()
                .map(|r| {
                    let mut item = shown(r);
                    item["id"] = json!(r.id);
                    item
                })
                .collect();
            Ok(Written {
                record: String::new(),
                before: Value::Null,
                after: json!({ "items": items, "total": total }),
            })
        }
        Some("update") => {
            let id = v["record"].as_str().unwrap_or_default();
            let gone = || ApiError::not_found("This record does not exist.");
            let m = records.module(module)?;
            for _ in 0..TRIES {
                let current = records
                    .get(org, module, id)
                    .await?
                    .filter(|r| r.deleted_at.is_none())
                    .filter(|r| Records::owns(m, owner.as_ref().map(|(_, e)| e.as_str()), r))
                    .ok_or_else(gone)?;
                let before = shown(&current);
                let version = current.version;
                let mut next = current.values.clone();
                next.extend(set.clone());
                let next = prepared(
                    records,
                    org,
                    module,
                    Some(current),
                    next,
                    owner.as_ref(),
                    actor,
                )
                .await?;
                match records
                    .update(org, module, id, &next, version, actor)
                    .await?
                {
                    Outcome::Done(after) => {
                        return Ok(Written {
                            record: after.id.clone(),
                            before,
                            after: shown(&after),
                        });
                    }
                    Outcome::NotFound => return Err(gone()),
                    Outcome::Conflict(_) => {}
                }
            }
            Err(ApiError::bad_request(
                "The record keeps changing. Run the workflow again.",
            ))
        }
        _ => Err(ApiError::bad_request(
            "A record action creates, updates, deletes or restores a record, or reads one or a few.",
        )),
    }
}

/// May the person write `module` here? Answers the owner field and their email when they are limited to their own.
async fn allowed(
    records: &Records,
    org: &str,
    module: &str,
    v: &Value,
    actor: &Actor,
) -> ApiResult<Option<(String, String)>> {
    if actor.email.is_empty() {
        return Err(ApiError::forbidden(
            "The workflow does not say who it runs as.",
        ));
    }
    let m = records.module(module)?;
    // Only the Workflows portal may send this event, so it can be believed about a platform admin, who is in no
    // organization's member list.
    let user = User {
        email: actor.email.clone(),
        name: String::new(),
        admin: v["platformAdmin"] == json!(true),
    };
    let all = catalog().ids();
    let access = tenancy::access(&records.db, &user, &records.def.id, org, &all)
        .await?
        .ok_or_else(|| {
            ApiError::forbidden(format!(
                "{} cannot open {} in this organization.",
                actor.email, records.def.name
            ))
        })?;
    if !user.admin && records.def.admin_only(module) {
        return Err(ApiError::forbidden(format!(
            "{} are for the platform team only.",
            m.name
        )));
    }
    Ok(m.owner
        .clone()
        .filter(|_| crate::http::limited(&user, &access))
        .map(|field| (field, user.email)))
}

/// The values to save, after the owner is put in and the portal's extension has looked at them.
async fn prepared(
    records: &Records,
    org: &str,
    module: &str,
    current: Option<RecordView>,
    mut values: Map<String, Value>,
    owner: Option<&(String, String)>,
    actor: &Actor,
) -> ApiResult<Map<String, Value>> {
    if let Some((field, email)) = owner {
        values.insert(field.clone(), json!(email));
    }
    records
        .prepare(Draft {
            org: org.to_owned(),
            module: module.to_owned(),
            via: Via::Workflow,
            kind: if current.is_some() {
                WriteKind::Update
            } else {
                WriteKind::Create
            },
            actor: actor.email.clone(),
            current,
            values,
        })
        .await
}
