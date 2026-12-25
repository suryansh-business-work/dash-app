//! Companies, contacts, deals and the activities on them: they link to each other (`account`, `person`, `deal`,
//! `lead`), a lead turns into all three ([`convert`]), each has a page with everything that happened ([`page`]), and
//! files of them are imported ([`import`]).
//!
//! Contacts and deals keep the company's name as text too (`company`), because Finance, Legal and the reactions of
//! other portals read it: an empty one is filled from the linked company, and a name without a link finds its company.

pub mod convert;
pub mod forecast;
pub mod import;
pub mod page;
#[cfg(test)]
mod tests;
pub mod touches;

use crate::leads::inbound::{exactly, matching};
use crate::rules::text;
use crate::store;
use axum::Router;
use mongodb::IndexModel;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::http::AppState;
use portal_engine::kit::{conflict, now_ms, stamp};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value, json};

pub const COMPANIES: &str = "companies";
pub const CONTACTS: &str = "contacts";
pub const DEALS: &str = "deals";
pub const ACTIVITIES: &str = "activities";
/// The CRM's own events it listens to: a won deal makes its company a client.
pub const DEAL_EVENTS: &str = "crm.deals.*";

pub fn router() -> Router<AppState> {
    page::router()
        .merge(convert::router())
        .merge(forecast::router())
        .merge(import::router())
}

pub async fn ensure_indexes(records: &Records) -> ApiResult<()> {
    for (module, keys) in [
        (CONTACTS, &["account", "lead"][..]),
        (DEALS, &["account", "person", "lead"]),
        (ACTIVITIES, &["account", "person", "deal"]),
    ] {
        for key in keys {
            let by = doc! { "orgId": 1, format!("values.{key}"): 1 };
            records
                .coll(module)
                .create_index(IndexModel::builder().keys(by).build())
                .await?;
        }
    }
    store::coll(&records.db, touches::TOUCHES)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "name": 1, "at": -1 })
                .build(),
        )
        .await?;
    store::coll(&records.db, touches::TOUCHES)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "email": 1, "at": -1 })
                .build(),
        )
        .await?;
    Ok(())
}

pub fn field_error(field: &str, message: &str) -> ApiError {
    let mut f = FieldErrors::new();
    f.insert(field.to_owned(), message.to_owned());
    ApiError::invalid(f)
}

/// The one live record of `module` titled `name`; none when there is none or more than one.
pub async fn named(
    records: &Records,
    org: &str,
    module: &str,
    name: &str,
) -> ApiResult<Option<RecordView>> {
    let mut found = matching(records, org, module, doc! { "values.name": exactly(name) }).await?;
    Ok(if found.len() == 1 { found.pop() } else { None })
}

/// The live record a `ref` value points at.
pub async fn linked(
    records: &Records,
    org: &str,
    module: &str,
    values: &Map<String, Value>,
    key: &str,
) -> ApiResult<Option<RecordView>> {
    let Some(id) = text(values, key) else {
        return Ok(None);
    };
    let found = records.get(org, module, &id).await?;
    Ok(found.filter(|r| r.deleted_at.is_none()))
}

/// Completes the links and names of a contact, deal or activity about to be saved.
pub async fn complete(
    records: &Records,
    org: &str,
    module: &str,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    if module == ACTIVITIES {
        // A note is nothing to do, and a call or meeting without a time is one that was just had.
        let kind = text(values, "kind").unwrap_or_default();
        let had = text(values, "dueAt").is_none() && matches!(kind.as_str(), "call" | "meeting");
        if had {
            values.insert("dueAt".into(), json!(stamp(now_ms())));
        }
        if had || kind == "note" {
            values.insert("status".into(), json!("done"));
        }
        return Ok(());
    }
    if module != CONTACTS && module != DEALS {
        return Ok(());
    }
    if module == DEALS
        && let Some(person) = linked(records, org, CONTACTS, values, "person").await?
    {
        values.insert(
            "contact".into(),
            person.values.get("name").cloned().unwrap_or_default(),
        );
        // The deal is with the company its contact works for, unless it says another.
        if text(values, "account").is_none()
            && text(values, "company").is_none()
            && let Some(a) = text(&person.values, "account")
        {
            values.insert("account".into(), json!(a));
        }
    }
    let company = text(values, "company");
    match (
        linked(records, org, COMPANIES, values, "account").await?,
        company,
    ) {
        (Some(a), None) => {
            values.insert(
                "company".into(),
                a.values.get("name").cloned().unwrap_or_default(),
            );
        }
        (None, Some(name)) => {
            if let Some(c) = named(records, org, COMPANIES, &name).await? {
                values.insert("account".into(), json!(c.id));
            }
        }
        (None, None) if module == DEALS => {
            let say = |field: &str, message: &str| (field.to_owned(), message.to_owned());
            return Err(ApiError::invalid(FieldErrors::from([
                say("account", "Pick or add the company."),
                say("company", "Or type who the deal is billed to."),
            ])));
        }
        _ => {}
    }
    Ok(())
}

/// The generic form, the record tools and reactions: `complete` before the record is checked and saved. A company
/// that is swapped for another takes its old name along unless a new one was typed.
pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if !matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let swapped = !draft.was("account").is_empty()
        && draft.was("account") != draft.text("account")
        && draft.was("company") == draft.text("company");
    if swapped {
        draft.values.remove("company");
    }
    if matches!(draft.module.as_str(), COMPANIES | CONTACTS) {
        // Where a record came from is never typed.
        let origin = if draft.kind == WriteKind::Create {
            format!("Added by {}", draft.actor)
        } else {
            draft.was("origin").to_owned()
        };
        draft.values.insert("origin".into(), json!(origin));
        if origin.is_empty() {
            draft.values.remove("origin");
        }
    }
    let (org, module) = (draft.org.clone(), draft.module.clone());
    complete(records, &org, &module, &mut draft.values).await?;
    forecast::dates(records, draft).await
}

/// Saves some values of a record over what it has; a clash with somebody else's change is tried again.
pub async fn patch(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    set: &Map<String, Value>,
    actor: &Actor,
) -> ApiResult<Option<RecordView>> {
    for _ in 0..3 {
        let Some(now) = records.get(org, module, id).await? else {
            return Ok(None);
        };
        let mut values = now.values;
        values.extend(set.clone());
        match records
            .update(org, module, id, &values, now.version, actor)
            .await?
        {
            Outcome::Done(r) => return Ok(Some(r)),
            Outcome::NotFound => return Ok(None),
            Outcome::Conflict(_) => {}
        }
    }
    Err(conflict("Somebody else is changing this record."))
}

/// How far each lifecycle stage is; a deal only moves somebody forward.
fn reached(stage: Option<&str>) -> usize {
    match stage {
        None => 0,
        Some("subscriber" | "lead") => 1,
        Some("opportunity") => 2,
        _ => 3,
    }
}

/// A deal moves its company and contact on: into a deal, and to a customer when it is won, which also makes the
/// company a client.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    touches::on_event(records, ev).await?;
    if !matches!(ev.kind.as_str(), "crm.deals.created" | "crm.deals.updated")
        || ev.source != records.def.id
        || ev.data["values"]["stage"] == "lost"
    {
        return Ok(());
    }
    let won = ev.data["values"]["stage"] == "won";
    let stage = if won { "customer" } else { "opportunity" };
    let moved = async {
        for (module, key) in [(COMPANIES, "account"), (CONTACTS, "person")] {
            let Some(id) = ev.data["values"][key].as_str() else {
                continue;
            };
            let Some(r) = records.get(&ev.org_id, module, id).await? else {
                continue;
            };
            let is = |k: &str| text(&r.values, k);
            let mut set = Map::new();
            if won && module == COMPANIES && is("status").as_deref() == Some("prospect") {
                set.insert("status".into(), json!("client"));
            }
            if reached(is("lifecycle").as_deref()) < reached(Some(stage)) {
                set.insert("lifecycle".into(), json!(stage));
            }
            if !set.is_empty() {
                let actor = Actor::person(&ev.actor);
                patch(records, &ev.org_id, module, id, &set, &actor).await?;
            }
        }
        Ok::<(), ApiError>(())
    };
    moved.await.map_err(|e| e.message)
}
