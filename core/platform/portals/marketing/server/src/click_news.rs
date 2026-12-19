//! Tells other portals how often a short link was opened (`marketing.link-clicks.updated`). Clicks are collected: one
//! event for a link at most every minute, whatever happens on it in between.

use crate::common::{live, tell};
use crate::util::{int, now_ms};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

/// Links with clicks nobody was told about, and what was told last.
pub const NEWS: &str = "_link_news";
pub const KIND: &str = "marketing.link-clicks.updated";
/// A little less than the minute between two runs, so that a run that comes early does not skip one.
const APART: i64 = 55_000;
const AT_ONCE: i64 = 500;

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(NEWS)
}

/// A link was opened; the next run tells it.
pub async fn note(records: &Records, org: &str, link: &str) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    coll(records)
        .update_one(
            doc! { "_id": link },
            doc! { "$set": { "orgId": org, "new": true } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// Every minute: one event for each link that was opened since its last one.
pub async fn tick(records: &Records, now: i64) -> ApiResult<usize> {
    let due =
        doc! { "new": true, "$or": [{ "toldAt": null }, { "toldAt": { "$lte": now - APART } }] };
    let rows = coll(records).find(due.clone()).limit(AT_ONCE).await?;
    let rows: Vec<Document> = rows.try_collect().await?;
    let mut told = 0;
    for row in &rows {
        let (link, org) = (
            row.get_str("_id").unwrap_or_default(),
            row.get_str("orgId").unwrap_or_default(),
        );
        // Marked first: a click that comes now is news again, and a second server finds nothing to tell.
        let mut mine = due.clone();
        mine.insert("_id", link);
        let set = doc! { "$set": { "new": false, "toldAt": now } };
        if coll(records).update_one(mine, set).await?.modified_count == 0 {
            continue;
        }
        if let Err(e) = send(records, org, link, row.get_i64("clicks").unwrap_or(0)).await {
            tracing::warn!(org, link, error = %e.message, "telling about clicks failed");
            note(records, org, link).await?;
            continue;
        }
        told += 1;
    }
    Ok(told)
}

async fn send(records: &Records, org: &str, link: &str, before: i64) -> ApiResult<()> {
    let Ok(r) = live(records, org, "links", link).await else {
        // A deleted link has nothing to say any more.
        coll(records).delete_one(doc! { "_id": link }).await?;
        return Ok(());
    };
    let clicks = int(&r.values, "clicks").unwrap_or(0);
    let mut values = Map::new();
    for k in [
        "code",
        "label",
        "channel",
        "campaign",
        "utmSource",
        "utmMedium",
        "utmCampaign",
        "lastClickAt",
    ] {
        values.insert(k.into(), r.values.get(k).cloned().unwrap_or(Value::Null));
    }
    values.insert("link".into(), json!(link));
    values.insert("clicks".into(), json!(clicks));
    values.insert("added".into(), json!((clicks - before).max(0)));
    let data = json!({
        "id": link, "title": r.values.get("label"), "values": values, "changed": ["clicks"], "source": null,
    });
    tell(records, org, KIND, "links@marketing", data).await?;
    coll(records)
        .update_one(doc! { "_id": link }, doc! { "$set": { "clicks": clicks } })
        .await?;
    Ok(())
}

pub async fn run(records: Records) -> Result<(), String> {
    let told = tick(&records, now_ms()).await;
    told.map(|_| ()).map_err(|e| e.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{BROWSER, ORG, world_of};

    #[tokio::test]
    async fn clicks_are_told_once_a_minute() {
        let w = world_of(true).await;
        let link = w
            .seed("links", json!({ "label": "Sale", "code": "sale", "destination": "https://shop.example.com/",
                "channel": "instagram", "medium": "social", "kind": "external", "utmSource": "instagram", "active": true, "clicks": 0 }))
            .await;
        let path = format!("/api/r/{ORG}/sale");
        let open = async || w.public(&path, &[("user-agent", BROWSER)]).await;
        let now = now_ms();
        assert_eq!(tick(&w.h.records, now).await.unwrap(), 0);
        open().await;
        open().await;
        assert_eq!(tick(&w.h.records, now).await.unwrap(), 1);
        open().await;
        assert_eq!(tick(&w.h.records, now + 10_000).await.unwrap(), 0);
        assert_eq!(tick(&w.h.records, now + 60_000).await.unwrap(), 1);
        assert_eq!(tick(&w.h.records, now + 120_000).await.unwrap(), 0);
        let told = w.h.told(KIND).await;
        let of = |n: usize, k: &str| told[n][k].clone();
        assert_eq!(told.len(), 2, "{told:?}");
        assert_eq!((of(0, "clicks"), of(0, "added")), (json!(2), json!(2)));
        assert_eq!((of(1, "clicks"), of(1, "added")), (json!(3), json!(1)));
        assert_eq!(
            (of(1, "link"), of(1, "code"), of(1, "utmSource")),
            (json!(link), json!("sale"), json!("instagram"))
        );
        assert!(of(1, "lastClickAt").is_string());

        // Nothing is said of a link that was deleted meanwhile.
        open().await;
        w.h.records
            .set_deleted(
                ORG,
                "links",
                &link,
                true,
                None,
                &portal_engine::records::Actor::person("owner@acme.com"),
            )
            .await
            .unwrap();
        tick(&w.h.records, now + 180_000).await.unwrap();
        assert_eq!(w.h.told(KIND).await.len(), 2);
        w.h.drop().await;
    }
}
