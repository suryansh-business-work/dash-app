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
    store::coll(&records.db, page::TOUCHES)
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

/// A won deal makes its company a client.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    page::on_event(records, ev).await?;
    if !matches!(ev.kind.as_str(), "crm.deals.created" | "crm.deals.updated")
        || ev.source != records.def.id
        || ev.data["values"]["stage"] != "won"
    {
        return Ok(());
    }
    let Some(id) = ev.data["values"]["account"].as_str() else {
        return Ok(());
    };
    let won = async {
        let found = records.get(&ev.org_id, COMPANIES, id).await?;
        let prospect =
            found.is_some_and(|c| text(&c.values, "status").as_deref() == Some("prospect"));
        if prospect {
            let mut set = Map::new();
            set.insert("status".into(), json!("client"));
            let actor = Actor::person(&ev.actor);
            patch(records, &ev.org_id, COMPANIES, id, &set, &actor).await?;
        }
        Ok::<(), ApiError>(())
    };
    won.await.map_err(|e| e.message)
}
