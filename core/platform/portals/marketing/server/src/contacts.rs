//! One contact per person. A lead in the CRM or a subscriber of the website becomes a contact (the reactions of
//! `portal.json`); when somebody with that address is here already, that contact is linked to them instead.

use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::reactions::source_ref;
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value};

const MODULE: &str = "contacts";
/// The records of other portals that become contacts.
const FROM: [&str; 2] = ["crm.leads.created", "website.subscribers.created"];

/// Finds the live contact of a person: by email address, or by phone number when there is no address.
fn same(org: &str, values: &Map<String, Value>) -> Option<Document> {
    let of = |k: &str| values.get(k).and_then(Value::as_str).map(str::trim);
    let full = |v: Option<&str>| v.filter(|t| !t.is_empty()).map(str::to_owned);
    let mut f = doc! { "orgId": org, "deletedAt": Bson::Null };
    if let Some(email) = full(of("email")) {
        f.insert("values.email", email.to_lowercase());
    } else {
        f.insert("values.phone", full(of("phone"))?);
    }
    Some(f)
}

/// The contact with this email address, phone number or social handle; the oldest when there are several.
pub async fn known(
    records: &Records,
    org: &str,
    email: &str,
    phone: &str,
    handle: &str,
) -> ApiResult<Option<RecordView>> {
    let mut any = Vec::new();
    let handle = handle.trim().trim_start_matches('@').to_lowercase();
    if !handle.is_empty() {
        let with = format!("@{handle}");
        any.push(doc! { "values.handle": { "$in": [&handle, &with] } });
    }
    for (key, is) in [
        ("email", email.trim().to_lowercase()),
        ("phone", phone.trim().to_owned()),
    ] {
        if !is.is_empty() {
            any.push(doc! { format!("values.{key}"): is });
        }
    }
    if any.is_empty() {
        return Ok(None);
    }
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "$or": any };
    let oldest = doc! { "createdAt": 1 };
    let one = records.coll(MODULE).find_one(filter).sort(oldest).await?;
    Ok(one.as_ref().map(RecordView::from_doc))
}

/// Refuses a contact made by another portal's record for somebody who is a contact already (the reaction is then
/// left out, and [`link`] ties the two together).
pub async fn once(records: &Records, d: &mut Draft) -> ApiResult<()> {
    if d.module != MODULE || d.via != Via::Reaction {
        return Ok(());
    }
    // Where somebody came from first stays, whatever tells of them later.
    let first = d.was("origin").to_owned();
    if !first.is_empty() {
        d.values.insert("origin".into(), Value::String(first));
    }
    if d.kind != WriteKind::Create {
        return Ok(());
    }
    let Some(f) = same(&d.org, &d.values) else {
        return Ok(());
    };
    if records.coll(MODULE).count_documents(f).await? > 0 {
        return Err(ApiError::bad_request("This person is a contact already."));
    }
    Ok(())
}

/// Links the contact somebody had before to their new lead or subscription, so later changes there reach it.
pub async fn link(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !FROM.contains(&ev.kind.as_str()) {
        return Ok(());
    }
    let found = ev.data["values"]
        .as_object()
        .and_then(|v| same(&ev.org_id, v));
    let (Some(mut f), Some(source)) = (found, source_ref(ev)) else {
        return Ok(());
    };
    let linked = records.find_by_source(&ev.org_id, MODULE, &source).await?;
    if linked.is_some() {
        return Ok(());
    }
    f.insert("source", Bson::Null);
    records
        .coll(MODULE)
        .update_one(f, doc! { "$set": { "source": source } })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::tests::{ORG, world};
    use portal_engine::events::Envelope;
    use serde_json::{Value, json};

    fn event(kind: &str, id: &str, values: Value) -> Envelope {
        let portal = kind.split('.').next().unwrap();
        let data = json!({ "id": id, "title": "Asha Rao", "values": values, "changed": ["city"], "source": null });
        Envelope::new(kind, portal, ORG, "", 0, data)
    }

    #[tokio::test]
    async fn somebody_who_is_a_contact_already_gets_no_second_one() {
        let w = world().await;
        let asha = json!({ "name": "Asha", "email": "asha@example.com", "stage": "new", "origin": "website" });
        w.seed("contacts", asha).await;
        w.seed(
            "contacts",
            json!({ "name": "Ravi", "phone": "+919876543210", "stage": "new" }),
        )
        .await;
        let lead = json!({ "email": "Asha@example.com", "company": "Blue Cafe", "stage": "new" });
        w.h.send(event("crm.leads.created", "l1", lead.clone()))
            .await;
        w.h.send(event("crm.leads.created", "l1", lead)).await;
        let calls = json!({ "phone": "+919876543210", "stage": "new" });
        w.h.send(event("crm.leads.created", "l2", calls)).await;
        assert_eq!(w.rows("contacts").await.len(), 2);
        // The lead and the contact are one person from now on.
        let lead = json!({ "email": "asha@example.com", "company": "Blue Cafe", "stage": "new" });
        w.h.send(event("crm.leads.updated", "l1", lead)).await;
        let rows = w.rows("contacts").await;
        let one = rows
            .iter()
            .find(|c| c["email"] == "asha@example.com")
            .unwrap();
        assert_eq!(
            (&one["company"], &one["origin"]),
            (&json!("Blue Cafe"), &json!("website"))
        );
        // Somebody new, and somebody nothing is known of, become contacts of their own.
        w.h.send(event(
            "website.subscribers.created",
            "s1",
            json!({ "email": "new@example.com" }),
        ))
        .await;
        w.h.send(event("crm.leads.created", "l3", json!({ "stage": "new" })))
            .await;
        assert_eq!(w.rows("contacts").await.len(), 4);
        w.h.drop().await;
    }
}
