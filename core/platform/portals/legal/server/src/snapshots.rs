//! What other portals copy of Legal. A portal that starts asks every portal to tell it again: HR, Employee and Tracker
//! then hear of the papers, requests and acceptances there were before them, as `legal.<module>.snapshot`. The id of such an
//! event names the record and its version, so a portal that heard it already skips it.
//!
//! [`PAPER`] carries one document or contract to the Employee portal, for the one person there who is asked to sign it.

use crate::copies;
use crate::rules::text;
use crate::settings;
use crate::signing::{REQUESTS, asked, to_read, waiting};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde_json::{Value, json};
use std::collections::HashMap;

/// A paper to sign, with its wording. Its id is the signature request's.
pub const PAPER: &str = "legal.papers-to-sign.snapshot";

/// Queues an event. One with the same id that still waits there stands for it.
pub async fn send(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let saved = records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await;
    match saved {
        Err(e) if !e.to_string().contains("E11000") => Err(e.into()),
        _ => {
            records.outbox_ready.notify_one();
            Ok(())
        }
    }
}

/// Tells the portal that started what it keeps of Legal.
pub async fn retell(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let modules: &[&str] = match ev.source.as_str() {
        "hr" => &[
            "documents",
            "contracts",
            "policies",
            "paper-groups",
            REQUESTS,
        ],
        "employee" => &["policies", REQUESTS, "acceptances"],
        // One of them can be what people agree to before their time is recorded.
        "tracker" => &["policies"],
        _ => return Ok(()),
    };
    let mut people = People::default();
    for module in modules {
        let mut all = records
            .coll(module)
            .find(doc! { "deletedAt": Bson::Null })
            .await?;
        while all.advance().await? {
            let d = all.deserialize_current()?;
            let org = d.get_str("orgId").unwrap_or_default();
            let r = RecordView::from_doc(&d);
            // Customers accept policies too: only who can open the Employee portal matters there.
            if *module == "acceptances" && !people.has(records, org, &r, "email").await? {
                continue;
            }
            retell_one(records, org, module, &r).await?;
            if *module == REQUESTS && ev.source == "employee" && (waiting(&r) || to_read(&r)) {
                // A request whose paper is gone has nothing to show.
                if let Ok((r, kind, target)) = asked(records, org, &r.id).await {
                    offer(records, org, &r, kind, &target).await?;
                }
            }
        }
    }
    Ok(())
}

async fn retell_one(records: &Records, org: &str, module: &str, r: &RecordView) -> ApiResult<()> {
    let title = records
        .def
        .module(module)
        .and_then(|m| r.values.get(&m.title_field));
    let data = json!({
        "id": r.id, "title": title, "values": records.shareable(module, &r.values), "changed": [], "source": r.source,
    });
    let kind = format!("legal.{module}.snapshot");
    let mut ev = Envelope::new(&kind, "legal", org, "legal@events", 0, data);
    ev.id = format!("snapshot-{module}-{}-{}", r.id, r.version);
    send(records, &ev).await
}

/// The members of each organization, read once.
#[derive(Default)]
struct People(HashMap<String, Vec<String>>);

impl People {
    async fn has(
        &mut self,
        records: &Records,
        org: &str,
        r: &RecordView,
        key: &str,
    ) -> ApiResult<bool> {
        if !self.0.contains_key(org) {
            let all = tenancy::members(&records.db, org).await?;
            let emails = all.into_iter().map(|m| m.email.to_lowercase()).collect();
            self.0.insert(org.to_owned(), emails);
        }
        let email = text(&r.values, key).unwrap_or_default().to_lowercase();
        Ok(self.0[org].contains(&email))
    }
}

/// Gives the Employee portal a document or contract one of the organization's people is asked to sign. Not one whose
/// wording is in a file, and none while typed signatures are off: those are signed with the link in the email.
pub async fn offer(
    records: &Records,
    org: &str,
    request: &RecordView,
    module: &str,
    target: &RecordView,
) -> ApiResult<()> {
    if !records.events
        || module == "policies"
        || copies::attached(target).is_some()
        || !People::default()
            .has(records, org, request, "signerEmail")
            .await?
        || !(to_read(request) || settings::read(records, org).await?.allow_type)
    {
        return Ok(());
    }
    let get = |k: &str| request.values.get(k).cloned().unwrap_or(Value::Null);
    let data = json!({
        "id": request.id, "title": get("title"), "changed": [], "source": null,
        "values": { "signerEmail": get("signerEmail"), "signerName": get("signerName"), "designation": get("designation"),
            "paper": copies::paper(module, target) },
    });
    let mut ev = Envelope::new(PAPER, "legal", org, &request.created_by, 0, data);
    // Who only reads it gets each new wording.
    ev.id = if to_read(request) {
        format!("paper-{}-{}", request.id, target.version)
    } else {
        format!("paper-{}", request.id)
    };
    send(records, &ev).await
}
