//! Workflows themselves: their details, their drawing with every version kept, and going live. Anyone of the
//! organization may draw; a drawing only runs on its own once an owner or admin makes it live.

use crate::check::{self, malformed};
use crate::drawing::Drawing;
use crate::runs::{self, busy, not_sound, runnable};
use crate::store::{self, Live, OPEN, Revision, Run, iso, now, short};
use crate::values::text_of;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// Versions kept per workflow.
const KEEP: i64 = 200;

/// Whoever asks, with what they may do here.
#[derive(Debug, Clone, Default)]
pub struct Who {
    pub email: String,
    /// A platform admin, who is in no organization's member list.
    pub platform: bool,
    /// An owner or admin of the organization.
    pub manager: bool,
}

impl Who {
    pub async fn of(s: &AppState, headers: &axum::http::HeaderMap, org: &str) -> ApiResult<Self> {
        let (user, access) = s.org(headers, org).await?;
        Ok(Self {
            manager: !limited(&user, &access),
            platform: user.admin,
            email: user.email,
        })
    }

    pub fn actor(&self) -> Actor {
        Actor::person(&self.email)
    }

    pub fn managers_only(&self, what: &str) -> ApiResult<()> {
        if self.manager {
            return Ok(());
        }
        Err(ApiError::forbidden(format!(
            "Only owners and admins may {what}."
        )))
    }

    /// Their own workflow, or any for a manager.
    pub fn may_edit(&self, w: &RecordView) -> bool {
        self.manager || w.created_by == self.email || field(w, "owner") == self.email
    }
}

pub fn field(w: &RecordView, key: &str) -> String {
    w.values.get(key).map(text_of).unwrap_or_default()
}

/// Changes some values of a record, again when someone else changed it in between.
pub async fn patch(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    set: &Map<String, Value>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let gone = || ApiError::not_found("This record does not exist.");
    for _ in 0..5 {
        let current = records.get(org, module, id).await?.ok_or_else(gone)?;
        let mut values = current.values.clone();
        values.extend(set.clone());
        match records
            .update(org, module, id, &values, current.version, actor)
            .await?
        {
            Outcome::Done(v) => return Ok(v),
            Outcome::NotFound => return Err(gone()),
            Outcome::Conflict(_) => {}
        }
    }
    Err(busy("It keeps changing. Try again."))
}

pub async fn find(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, "workflows", id)
        .await?
        .filter(|w| w.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("This workflow does not exist."))
}

pub async fn editable(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<RecordView> {
    let w = find(records, org, id).await?;
    if !who.may_edit(&w) {
        return Err(ApiError::forbidden(
            "Only its owner, or an owner or admin of the organization, may change this workflow.",
        ));
    }
    Ok(w)
}

pub async fn latest(records: &Records, org: &str, id: &str) -> ApiResult<Revision> {
    store::of(records)
        .revisions()
        .find_one(doc! { "orgId": org, "workflow": id })
        .sort(doc! { "number": -1 })
        .await?
        .ok_or_else(|| ApiError::not_found("This workflow has no drawing."))
}

/// Its name and what it is for.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Details {
    pub name: String,
    pub description: String,
    /// What it should achieve, in one line.
    pub goal: String,
    /// Email of whoever looks after it; told when it fails.
    pub owner: String,
    /// One of the organization's workflow categories.
    pub category: String,
}

impl Details {
    async fn checked(
        &self,
        records: &Records,
        org: &str,
        who: &Who,
    ) -> ApiResult<Map<String, Value>> {
        let owner = self.owner.trim().to_lowercase();
        if !owner.is_empty() && owner != who.email {
            let known = is_email(&owner) && records.staff().is_staff(org, &owner).await?;
            if !known {
                return Err(ApiError::invalid(BTreeMap::from([(
                    "owner".to_owned(),
                    "Pick a colleague of this organization.".to_owned(),
                )])));
            }
        }
        let text = |t: &str| match t.trim() {
            "" => Value::Null,
            t => json!(t),
        };
        Ok(Map::from_iter([
            ("name".to_owned(), text(&self.name)),
            ("description".to_owned(), text(&self.description)),
            ("goal".to_owned(), text(&self.goal)),
            ("owner".to_owned(), text(&owner)),
            ("category".to_owned(), text(&self.category)),
        ]))
    }
}

fn starts(d: &Drawing) -> Value {
    let mut out = Vec::new();
    if d.starts.by_hand != "nobody" {
        out.push("hand");
    }
    if !d.starts.events.is_empty() {
        out.push("event");
    }
    json!(out)
}

/// A new draft. `made_with`: blank, template, copy or ai.
pub async fn create(
    records: &Records,
    org: &str,
    who: &Who,
    mut details: Details,
    drawing: Drawing,
    made_with: &str,
) -> ApiResult<RecordView> {
    if let Some(why) = malformed(&drawing) {
        return Err(ApiError::bad_request(why));
    }
    if details.owner.is_empty() && is_email(&who.email) {
        details.owner.clone_from(&who.email);
    }
    let mut values = details.checked(records, org, who).await?;
    values.insert("status".into(), json!("draft"));
    values.insert("revision".into(), json!(1));
    values.insert("madeWith".into(), json!(made_with));
    values.insert("starts".into(), starts(&drawing));
    let w = records
        .create(org, "workflows", &values, None, &who.actor())
        .await?;
    keep(records, org, &w.id, 1, drawing.cleaned(), "", &who.email).await?;
    Ok(w)
}

async fn keep(
    records: &Records,
    org: &str,
    id: &str,
    number: i64,
    drawing: Drawing,
    note: &str,
    by: &str,
) -> ApiResult<()> {
    let row = Revision {
        id: format!("{id}|{number}"),
        org_id: org.to_owned(),
        workflow: id.to_owned(),
        number,
        drawing,
        note: short(note.trim(), 200),
        by: by.to_owned(),
        at: now(),
    };
    store::of(records)
        .revisions()
        .insert_one(&row)
        .await
        .map_err(|e| {
            if store::duplicate(&e) {
                busy("Someone else saved this workflow first. Reload it to see their version.")
            } else {
                e.into()
            }
        })?;
    Ok(())
}

pub async fn save_details(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    details: &Details,
) -> ApiResult<Value> {
    editable(records, org, who, id).await?;
    let set = details.checked(records, org, who).await?;
    patch(records, org, "workflows", id, &set, &who.actor()).await?;
    get(records, org, who, id).await
}

/// Saves the drawing as the next version. `base` is the version it was drawn from.
pub async fn save_drawing(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    base: i64,
    drawing: Drawing,
    note: &str,
) -> ApiResult<Value> {
    editable(records, org, who, id).await?;
    if let Some(why) = malformed(&drawing) {
        return Err(ApiError::bad_request(why));
    }
    let last = latest(records, org, id).await?;
    if last.number != base {
        return Err(busy(format!(
            "{} saved version {} in the meantime. Reload it to see their version.",
            last.by, last.number
        )));
    }
    let drawing = drawing.cleaned();
    if drawing != last.drawing {
        let number = last.number + 1;
        let starts = starts(&drawing);
        keep(records, org, id, number, drawing, note, &who.email).await?;
        let set = Map::from_iter([
            ("revision".to_owned(), json!(number)),
            ("starts".to_owned(), starts),
        ]);
        patch(records, org, "workflows", id, &set, &who.actor()).await?;
        let live = runs::live(records, org, id)
            .await?
            .map_or(0, |l| l.revision);
        store::of(records)
            .revisions()
            .delete_many(doc! { "orgId": org, "workflow": id, "number": { "$lte": number - KEEP, "$ne": live } })
            .await?;
    }
    get(records, org, who, id).await
}

pub async fn restore(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    number: i64,
) -> ApiResult<Value> {
    let old = revision(records, org, id, number).await?;
    let base = latest(records, org, id).await?.number;
    let note = format!("Version {number} again");
    save_drawing(records, org, who, id, base, old.drawing, &note).await
}

pub async fn revision(records: &Records, org: &str, id: &str, number: i64) -> ApiResult<Revision> {
    find(records, org, id).await?;
    store::of(records)
        .revision(org, id, number)
        .await?
        .ok_or_else(|| ApiError::not_found("This version does not exist any more."))
}

pub async fn revisions(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let w = find(records, org, id).await?;
    let rows: Vec<Revision> = store::of(records)
        .revisions()
        .find(doc! { "orgId": org, "workflow": id })
        .sort(doc! { "number": -1 })
        .limit(KEEP)
        .await?
        .try_collect()
        .await?;
    let live = w.values.get("liveRevision").and_then(Value::as_i64);
    let on = field(&w, "status") == "live";
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({ "number": r.number, "note": r.note, "by": r.by, "at": iso(r.at),
                "steps": r.drawing.nodes.len(), "live": on && live == Some(r.number) })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// Everything the workflow's page needs.
pub async fn get(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    let w = find(records, org, id).await?;
    let last = latest(records, org, id).await?;
    let settings = store::of(records).settings(org).await?;
    let live = runs::live(records, org, id).await?;
    let issues = check::check(&last.drawing, &settings.blocked);
    Ok(
        json!({ "workflow": w.json(), "revision": last.number, "drawing": last.drawing, "issues": issues,
        "savedBy": last.by, "savedAt": iso(last.at),
        "live": live.as_ref().map(|l| json!({ "revision": l.revision, "person": l.person,
            "skipped": l.skipped, "skippedAt": l.skipped_at.map(iso) })),
        "may": { "edit": who.may_edit(&w), "manage": who.manager,
            "run": may_run(who, &last.drawing, live.is_some()) } }),
    )
}

fn may_run(who: &Who, d: &Drawing, live: bool) -> bool {
    live && match d.starts.by_hand.as_str() {
        "nobody" => false,
        "admins" => who.manager,
        _ => true,
    }
}

/// Makes the latest version the one that runs.
pub async fn go_live(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    who.managers_only("make a workflow live")?;
    find(records, org, id).await?;
    let last = latest(records, org, id).await?;
    let settings = store::of(records).settings(org).await?;
    runnable(&last.drawing, &settings)?;
    for n in last
        .drawing
        .nodes
        .iter()
        .filter(|n| n.kind == "run_workflow")
    {
        let other = n.config.get("workflow").map(text_of).unwrap_or_default();
        if other == id || runs::live(records, org, &other).await?.is_none() {
            let why = if other == id {
                "A workflow cannot run itself."
            } else {
                "The workflow it runs is not live."
            };
            return Err(not_sound(&[crate::drawing::issue(&n.id, why)]));
        }
    }
    let mut events: Vec<String> = last
        .drawing
        .starts
        .events
        .iter()
        .map(|e| e.event.clone())
        .collect();
    events.sort();
    events.dedup();
    let row = Live {
        workflow: id.to_owned(),
        org_id: org.to_owned(),
        revision: last.number,
        events,
        person: who.email.clone(),
        platform_admin: who.platform,
        skipped: None,
        skipped_at: None,
        warned_at: None,
    };
    store::of(records)
        .live()
        .replace_one(doc! { "_id": id, "orgId": org }, &row)
        .upsert(true)
        .await?;
    let set = Map::from_iter([
        ("status".to_owned(), json!("live")),
        ("liveRevision".to_owned(), json!(last.number)),
        ("liveBy".to_owned(), json!(who.email)),
        ("starts".to_owned(), starts(&last.drawing)),
    ]);
    patch(records, org, "workflows", id, &set, &who.actor()).await?;
    get(records, org, who, id).await
}

/// No new runs; runs on their way finish.
pub async fn take_down(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    who.managers_only("pause a workflow")?;
    find(records, org, id).await?;
    let gone = store::of(records)
        .live()
        .delete_one(doc! { "_id": id, "orgId": org })
        .await?;
    if gone.deleted_count == 0 {
        return Err(busy("This workflow is not live."));
    }
    let set = Map::from_iter([("status".to_owned(), json!("paused"))]);
    patch(records, org, "workflows", id, &set, &who.actor()).await?;
    get(records, org, who, id).await
}

pub async fn remove(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    let w = editable(records, org, who, id).await?;
    if runs::live(records, org, id).await?.is_some() {
        return Err(busy("Pause the workflow before you delete it."));
    }
    let s = store::of(records);
    let open = doc! { "orgId": org, "workflow": id, "status": { "$in": OPEN.to_vec() } };
    if s.runs().count_documents(open).await? > 0 {
        return Err(busy("Some of its runs have not ended. Stop them first."));
    }
    s.schedules()
        .delete_many(doc! { "orgId": org, "workflow": id })
        .await?;
    s.trust()
        .delete_many(doc! { "orgId": org, "workflow": id })
        .await?;
    s.ideas()
        .delete_many(doc! { "orgId": org, "workflow": id })
        .await?;
    records
        .set_deleted(org, "workflows", id, true, None, &who.actor())
        .await?;
    Ok(json!({ "id": w.id, "deleted": true }))
}

/// Runs it by hand: the live version, or a test of the latest drawing that sends and changes nothing.
pub async fn run(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    given: &Value,
    test: bool,
) -> ApiResult<Run> {
    let w = find(records, org, id).await?;
    let settings = store::of(records).settings(org).await?;
    let base = if test {
        editable(records, org, who, id).await?;
        let last = latest(records, org, id).await?;
        runnable(&last.drawing, &settings)?;
        Run {
            org_id: org.to_owned(),
            workflow: id.to_owned(),
            name: field(&w, "name"),
            revision: last.number,
            drawing: last.drawing,
            test: true,
            ..Run::default()
        }
    } else {
        let live = runs::live(records, org, id).await?.ok_or_else(|| {
            busy("This workflow is not live. Test it, or ask an admin to make it live.")
        })?;
        let base = runs::of_live(records, &live).await?;
        if !may_run(who, &base.drawing, true) {
            return Err(ApiError::forbidden(
                "You may not run this workflow by hand.",
            ));
        }
        base
    };
    // Someone who is no person (an AI client) runs it for whoever made it live.
    let person = if is_email(&who.email) && !who.email.starts_with("mcp@") {
        who.email.clone()
    } else {
        base.person.clone()
    };
    let own = person == who.email;
    let run = Run {
        inputs: runs::inputs(&base.drawing, given)?,
        trigger: "hand".into(),
        started_by: who.email.clone(),
        platform_admin: if own {
            who.platform
        } else {
            base.platform_admin
        },
        person,
        ..base
    };
    runs::begin(records, run).await
}

/// Every workflow with how it did in the last 30 days.
pub async fn list(records: &Records, org: &str, who: &Who) -> ApiResult<Value> {
    let all = records.all(org, "workflows", &Map::new()).await?;
    let pipeline = [
        doc! { "$match": { "orgId": org, "test": false, "createdAt": { "$gt": store::later(-30 * 86_400) } } },
        doc! { "$sort": { "createdAt": 1 } },
        doc! { "$group": { "_id": "$workflow", "runs": { "$sum": 1 },
        "succeeded": { "$sum": { "$cond": [{ "$eq": ["$status", "succeeded"] }, 1, 0] } },
        "failed": { "$sum": { "$cond": [{ "$eq": ["$status", "failed"] }, 1, 0] } },
        "open": { "$sum": { "$cond": [{ "$in": ["$status", OPEN.to_vec()] }, 1, 0] } },
        "lastStatus": { "$last": "$status" }, "lastAt": { "$last": "$createdAt" } } },
    ];
    let rows: Vec<Document> = store::of(records)
        .raw(store::RUNS)
        .aggregate(pipeline)
        .await?
        .try_collect()
        .await?;
    let figures: HashMap<String, Value> = rows
        .iter()
        .map(|d| {
            let n = |k: &str| crate::insights::int(d, k);
            let at = d.get_datetime("lastAt").ok().copied().map(iso);
            (
                d.get_str("_id").unwrap_or_default().to_owned(),
                json!({ "runs": n("runs"), "succeeded": n("succeeded"), "failed": n("failed"), "open": n("open"),
                    "lastStatus": d.get_str("lastStatus").unwrap_or_default(), "lastAt": at }),
            )
        })
        .collect();
    let items: Vec<Value> = all
        .iter()
        .rev()
        .map(|w| {
            json!({ "id": w.id, "values": w.values, "updatedAt": w.updated_at, "createdBy": w.created_by,
                "mayEdit": who.may_edit(w), "figures": figures.get(&w.id) })
        })
        .collect();
    Ok(json!({ "items": items, "mayManage": who.manager }))
}
