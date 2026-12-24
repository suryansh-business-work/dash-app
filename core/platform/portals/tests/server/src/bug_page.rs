//! The page of one bug: what it is, how often and where it was seen (by environment), how many people it touched, on
//! what kind of device it was seen last, the stack of the error, and how its status changed. Bugs that came from an
//! error of an app know all of it; one a person wrote knows what they wrote.

use crate::errors::{environments, errors};
use crate::util::{iso, live, number, text};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::changes::Wanted;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::{Value, json};

/// How many status changes a page lists.
const CHANGES: i64 = 50;

fn said(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

fn when(d: &Document, key: &str) -> Option<String> {
    d.get_datetime(key).ok().map(|t| iso(*t))
}

/// `[from, to]` of every change of the status, newest first.
async fn status_changes(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Value>> {
    let wanted = Wanted {
        record: Some(id.to_owned()),
        field: Some("status".into()),
        page: 1,
        page_size: CHANGES,
        ..Wanted::default()
    };
    let rows = records.changes(org, "bugs", &wanted).await?;
    let mut out = Vec::new();
    for item in rows["items"].as_array().into_iter().flatten() {
        let Some(change) = item["fields"]
            .as_array()
            .and_then(|all| all.iter().find(|f| f["field"] == "status"))
        else {
            continue;
        };
        out.push(json!({ "at": item["at"], "by": item["by"], "from": change["old"], "to": change["new"] }));
    }
    Ok(out)
}

/// The page of one bug.
pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let mut bug = live(records, org, "bugs", id).await?;
    let def = records.def_for(org);
    if let Some(m) = def.module("bugs") {
        records
            .with_refs(org, m, std::slice::from_mut(&mut bug))
            .await?;
    }
    let print = text(&bug.values, "testKey")
        .strip_prefix("error:")
        .unwrap_or_default()
        .to_owned();
    let (mut error, mut seen): (Option<Document>, Vec<Document>) = (None, Vec::new());
    if !print.is_empty() {
        error = errors(records)
            .find_one(doc! { "orgId": org, "fingerprint": &print })
            .await?;
        seen = environments(records)
            .find(doc! { "orgId": org, "fingerprint": &print })
            .sort(doc! { "lastSeenAt": -1, "_id": 1 })
            .await?
            .try_collect()
            .await?;
    }
    let mut places: Vec<Value> = seen
        .iter()
        .map(|d| json!({ "environment": said(d, "environment"), "count": number(d.get("count")),
            "platform": said(d, "platform"), "release": said(d, "release"), "lastSeenAt": when(d, "lastSeenAt") }))
        .collect();
    if places.is_empty() && !text(&bug.values, "environment").is_empty() {
        // A bug without the log of an error knows the one place it was raised in.
        places.push(json!({ "environment": text(&bug.values, "environment"), "count": crate::util::int(&bug.values, "occurrences").max(1),
            "platform": "", "release": text(&bug.values, "build"), "lastSeenAt": text(&bug.values, "lastSeenAt") }));
    }
    let last_device = seen
        .iter()
        .map(|d| said(d, "platform"))
        .chain(error.iter().map(|e| said(e, "platform")))
        .find(|p| !p.is_empty())
        .unwrap_or_default();
    let about = error.as_ref().map(|e| {
        json!({ "name": said(e, "errorName"), "message": said(e, "message"), "level": said(e, "level"), "app": said(e, "app"),
            "page": said(e, "page"), "component": said(e, "component"), "release": said(e, "release"),
            "firstSeenAt": when(e, "firstSeenAt"), "lastSeenAt": when(e, "lastSeenAt") })
    });
    Ok(json!({
        "bug": bug.json(),
        "error": about,
        "stack": error.as_ref().map(|e| said(e, "stack")).unwrap_or_default(),
        "environments": places,
        "lastDevice": last_device,
        "statusChanges": status_changes(records, org, id).await?,
    }))
}
