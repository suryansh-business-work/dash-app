//! What an audience filter can ask about a contact that is not written in the contact itself: whether they are a
//! customer, when they were here, how often and for how much, what they did with campaigns, and the organization's own
//! fields. It is only read when a filter asks for it.

use crate::audiences::{Definition, FACTS, OWN};
use crate::campaign_engine::RECIPIENTS;
use crate::common::every;
use crate::util::instant;
use crate::{own_fields, winback};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::json;
use std::collections::HashMap;

/// The campaign facts and the time of a recipient each one is.
const DID: [(&str, &str); 4] = [
    ("campaignSent", "$values.sentAt"),
    ("campaignOpened", "$values.openedAt"),
    ("campaignClicked", "$values.clickedAt"),
    ("campaignReplied", "$values.repliedAt"),
];

/// Every contact, with the facts one of these definitions filters on.
pub async fn contacts(
    records: &Records,
    org: &str,
    defs: &[Definition],
) -> ApiResult<Vec<RecordView>> {
    let mut all = every(records, org, "contacts").await?;
    let asked = |f: &dyn Fn(&str) -> bool| {
        let rules = defs.iter().flat_map(|d| &d.groups).flat_map(|g| &g.rules);
        rules.into_iter().any(|r| f(&r.field))
    };
    if asked(&|f| f.starts_with(OWN)) {
        for c in &mut all {
            for (k, v) in own_fields::values(&c.values) {
                c.values.insert(format!("{OWN}{k}"), json!(v));
            }
        }
    }
    if asked(&|f| DID.iter().any(|(k, _)| *k == f)) {
        let mut did = campaigns(records, org).await?;
        for c in &mut all {
            for (k, at) in did.remove(&c.id).unwrap_or_default() {
                c.values.insert(k.into(), json!(at));
            }
        }
    }
    let customer = |f: &str| FACTS.contains(&f) && !DID.iter().any(|(k, _)| *k == f);
    if asked(&customer) {
        let mut known = winback::facts(records, org).await?;
        for c in &mut all {
            let Some(f) = known.remove(&c.id) else {
                continue;
            };
            c.values.insert("customer".into(), json!(f.customer));
            c.values.insert("visits".into(), json!(f.visits));
            c.values.insert("spent".into(), json!(f.spent));
            if let Some(at) = f.last {
                c.values.insert("customerSeen".into(), json!(instant(at)));
            }
        }
    }
    Ok(all)
}

/// The last time each contact got, opened, pressed or answered a campaign message.
async fn campaigns(
    records: &Records,
    org: &str,
) -> ApiResult<HashMap<String, Vec<(&'static str, String)>>> {
    let mut group = doc! { "_id": "$values.contact" };
    for (k, at) in DID {
        group.insert(k, doc! { "$max": at });
    }
    let docs: Vec<Document> = records
        .coll(RECIPIENTS)
        .aggregate([
            doc! { "$match": { "orgId": org, "deletedAt": Bson::Null } },
            doc! { "$group": group },
        ])
        .await?
        .try_collect()
        .await?;
    let times = |d: &Document| {
        let at = |k: &'static str| d.get_str(k).ok().map(|t| (k, t.to_owned()));
        DID.iter().filter_map(|(k, _)| at(k)).collect()
    };
    let one = |d: &Document| Some((d.get_str("_id").ok()?.to_owned(), times(d)));
    Ok(docs.iter().filter_map(one).collect())
}
