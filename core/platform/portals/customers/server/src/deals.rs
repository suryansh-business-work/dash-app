//! A deal won in the CRM makes its company a customer, or completes the one there is. The CRM keeps its contacts and deals,
//! Finance makes the invoice and Legal the contract; here is only who the customer is, and the deal on their timeline.
//!
//! A deal names its company and contact but not how to reach them, so a small copy of the CRM's contacts is kept.

use crate::kit::{Get, Values, locked, patch, vals};
use crate::people::{self, phone_key};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, RecordView, Records, escape};
use portal_engine::values::is_email;
use serde_json::json;

const CONTACTS: &str = "_customers_contacts";

pub fn bindings() -> Vec<String> {
    let contacts =
        ["created", "updated", "deleted", "restored"].map(|did| format!("crm.contacts.{did}"));
    let deals = ["created", "updated"].map(|did| format!("crm.deals.{did}"));
    contacts.into_iter().chain(deals).collect()
}

pub async fn heard(records: &Records, ev: &Envelope, v: &Values, by: &Actor) -> ApiResult<()> {
    if ev.kind.starts_with("crm.contacts.") {
        contact(records, ev, v).await
    } else {
        deal(records, ev, v, by).await
    }
}

async fn contact(records: &Records, ev: &Envelope, v: &Values) -> ApiResult<()> {
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    let coll = records.db.collection::<Document>(CONTACTS);
    let key = doc! { "_id": format!("{}:{source}", ev.org_id) };
    if ev.kind.ends_with(".deleted") || v.s("company").trim().is_empty() {
        coll.delete_one(key).await?;
        return Ok(());
    }
    let row = doc! {
        "orgId": &ev.org_id, "name": v.s("name").trim(), "company": v.s("company").trim(), "phone": v.s("phone"), "email": v.s("email"),
    };
    coll.replace_one(key, row).upsert(true).await?;
    Ok(())
}

/// The same words, however they are written in capitals.
fn same(text: &str) -> Document {
    doc! { "$regex": format!("^\\s*{}\\s*$", escape(text.trim())), "$options": "i" }
}

/// How to reach a company: the contact the deal names, or the only one the company has.
async fn reach(records: &Records, org: &str, v: &Values) -> ApiResult<Values> {
    let mut of = doc! { "orgId": org, "company": same(v.s("company")) };
    if !v.s("contact").trim().is_empty() {
        of.insert("name", same(v.s("contact")));
    }
    let coll = records.db.collection::<Document>(CONTACTS);
    let mut rows = coll.find(of).limit(2).await?;
    let mut found = vec![];
    while rows.advance().await? {
        found.push(rows.deserialize_current()?);
    }
    let one = if found.len() == 1 { found.pop() } else { None };
    let text = |key: &str| {
        let row = one.as_ref();
        row.and_then(|r| r.get_str(key).ok())
            .unwrap_or_default()
            .to_owned()
    };
    let name = if text("name").is_empty() {
        v.s("contact").trim().to_owned()
    } else {
        text("name")
    };
    let mut out = vals(json!({ "contactPerson": name }));
    // A number belongs to one customer: a person who is here with it keeps it.
    if let Some(key) = phone_key(&text("phone"))
        && people::by_key(records, org, &key).await?.is_none()
    {
        out.insert("phone".into(), json!(text("phone")));
        out.insert("phoneKey".into(), json!(key));
    }
    let email = text("email").trim().to_lowercase();
    if is_email(&email) {
        out.insert("email".into(), json!(email));
    }
    Ok(out)
}

/// The company of a won deal: made, or given what it lacks.
async fn company(records: &Records, org: &str, v: &Values, by: &Actor) -> ApiResult<RecordView> {
    locked(records, org, "people", async {
        let here = doc! { "orgId": org, "deletedAt": null, "values.kind": "company", "values.name": same(v.s("company")) };
        let coll = records.db.collection::<Document>("customers");
        let known = coll.find_one(here).await?.map(|d| RecordView::from_doc(&d));
        let mut news = reach(records, org, v).await?;
        news.retain(|_, x| *x != json!(""));
        let Some(c) = known else {
            let mut all = people::fresh();
            all.extend(vals(json!({ "name": v.s("company").trim(), "kind": "company" })));
            all.extend(news);
            return records.create(org, "customers", &all, None, by).await;
        };
        news.retain(|key, _| c.s(key).is_empty());
        if news.is_empty() {
            return Ok(c);
        }
        patch(records, org, "customers", &c.id, &news, by).await
    })
    .await
}

async fn deal(records: &Records, ev: &Envelope, v: &Values, by: &Actor) -> ApiResult<()> {
    let org = &ev.org_id;
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    let known = records.find_by_source(org, "activity", &source).await?;
    if known.is_none() && (v.s("stage") != "won" || v.s("company").trim().is_empty()) {
        return Ok(());
    }
    let title: String = format!("Deal: {}", v.s("name")).chars().take(200).collect();
    // What is paid comes from Finance's side of things; a won deal alone is not money spent.
    let mut entry = vals(json!({
        "title": title, "kind": "deal", "portal": "crm", "status": v.s("stage"), "amount": v.f("value"), "counted": false,
    }));
    let customer = if let Some(e) = known {
        patch(records, org, "activity", &e.id, &entry, by).await?;
        e.s("customer").to_owned()
    } else {
        let c = company(records, org, v, by).await?;
        entry.insert("customer".into(), json!(c.id));
        entry.insert("at".into(), json!(ev.occurred_at));
        records
            .create(org, "activity", &entry, Some(source), by)
            .await?;
        c.id
    };
    // The company may be gone by now; the entry then stays as it is.
    let here = records.get(org, "customers", &customer).await?;
    if here.is_some_and(|c| c.deleted_at.is_none()) {
        people::count(records, org, &customer, by).await?;
    }
    Ok(())
}
