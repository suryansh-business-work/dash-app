//! What Analytics draws the platform team's dashboards from (`tech.readings.snapshot`): the machine, its database, how
//! fast every portal answers, and how many configuration keys are missing. Numbers and names only, never a key's value.
//! They travel under the organization `platform`, the keys under the one whose list they are in. Nothing is counted or
//! logged as activity, and a reading heard twice is the same reading.

use crate::clock::{flag, format, now_ms, text};
use crate::portals;
use crate::routes::every;
use crate::server::{self, Machine};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

const EVENT: &str = "tech.readings.snapshot";
pub const PLATFORM: &str = "platform";
/// Who hears all that is kept when it starts.
const LISTENER: &str = "analytics";
const KEYS: &str = "env-keys";
pub const PORTALS_EVERY: Duration = Duration::from_secs(900);
pub const EVERY: Duration = Duration::from_secs(3600);
/// The most readings in one event.
const MOST: usize = 1_000;

/// One reading of `v` at a time, with the parts it is made of.
pub fn reading(at: i64, v: Value, parts: Vec<Value>) -> Value {
    json!({ "at": format(at), "v": v, "parts": parts })
}

pub async fn tell(
    records: &Records,
    org: &str,
    what: &str,
    rows: &[Value],
) -> mongodb::error::Result<()> {
    if !records.events {
        return Ok(());
    }
    let outbox = records.db.collection::<Document>(OUTBOX);
    for some in rows.chunks(MOST) {
        let data = json!({ "what": what, "rows": some });
        let ev = Envelope::new(EVENT, "tech", org, PLATFORM, 0, data);
        outbox.insert_one(ev.outbox_doc()).await?;
    }
    records.outbox_ready.notify_one();
    Ok(())
}

/// Asks every portal for its health once, at the address people use.
pub async fn ask_portals(records: &Records) -> Result<(), String> {
    let parts = portals::answers(records).await;
    let slot = i64::try_from(PORTALS_EVERY.as_millis()).unwrap_or(i64::MAX);
    let at = now_ms().div_euclid(slot) * slot;
    tell(
        records,
        PLATFORM,
        "portals",
        &[reading(at, json!({}), parts)],
    )
    .await
    .map_err(|e| e.to_string())
}

/// The size and the state of the database, and the keys of every organization that keeps a list of them.
pub async fn look(records: &Records) -> Result<(), String> {
    let slot = i64::try_from(EVERY.as_millis()).unwrap_or(i64::MAX);
    let at = now_ms().div_euclid(slot) * slot;
    let (v, parts) = server::sizes(&records.db).await;
    tell(records, PLATFORM, "database", &[reading(at, v, parts)])
        .await
        .map_err(|e| e.to_string())?;
    tell_keys(records, at).await.map_err(|e| e.message)
}

async fn tell_keys(records: &Records, at: i64) -> ApiResult<()> {
    let table = records.db.collection::<Document>(KEYS);
    let orgs = table
        .distinct("orgId", doc! { "deletedAt": Bson::Null })
        .await?;
    for org in orgs.iter().filter_map(Bson::as_str) {
        let keys = every(records, org, KEYS).await?;
        let (mut all, mut set, mut missing) = (0, 0, 0);
        let mut places: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
        for k in &keys {
            let name = text(&k.values, "name").unwrap_or_default();
            let (present, required) = (
                flag(&k.values, "present"),
                flag(&k.values, "required") && !crate::envkeys::managed(&name),
            );
            let word = |key| text(&k.values, key).unwrap_or_default();
            let place = format!("{} / {}", word("service"), word("environment"));
            let one = places.entry(place).or_default();
            let (is_set, is_missing) = (i64::from(present), i64::from(required && !present));
            *one = (one.0 + 1, one.1 + is_set, one.2 + is_missing);
            (all, set, missing) = (all + 1, set + is_set, missing + is_missing);
        }
        let of = |(keys, set, missing)| json!({ "keys": keys, "set": set, "missing": missing });
        let parts = places
            .into_iter()
            .map(|(name, n)| json!({ "name": name, "v": of(n) }))
            .collect();
        tell(
            records,
            org,
            KEYS,
            &[reading(at, of((all, set, missing)), parts)],
        )
        .await?;
    }
    Ok(())
}

/// When Analytics starts it hears the machine's last month and how things are now, so that its dashboards are not
/// empty. On any other event nothing happens.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != portal_engine::setup::SNAPSHOT_REQUEST || ev.source != LISTENER {
        return Ok(());
    }
    let said = |e: mongodb::error::Error| e.to_string();
    let rows = server::kept(&records.db).await.map_err(said)?;
    tell(records, PLATFORM, "server", &rows)
        .await
        .map_err(said)?;
    look(records).await
}

/// Keeps a reading of the machine and tells it.
pub async fn keep(records: &Records, machine: &Machine) -> Result<(), String> {
    let Some(row) = server::keep(records, machine).await? else {
        return Ok(());
    };
    tell(records, PLATFORM, "server", &[row])
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tech;
    use crate::tests::{ORG, world_with};
    use futures::TryStreamExt;

    async fn told(records: &Records, what: &str) -> Vec<Value> {
        let rows: Vec<Document> = records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": EVENT })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        rows.iter()
            .map(|d| serde_json::from_str(d.get_str("body").unwrap()).unwrap())
            .filter(|e: &Value| e["data"]["what"] == what)
            .collect()
    }

    #[tokio::test]
    async fn the_database_and_the_keys_are_told_without_a_value() {
        let w = world_with(Tech::default(), true).await;
        for (name, environment, present) in [
            ("DATABASE_URL", "production", true),
            ("REDIS_URL", "production", false),
            ("REDIS_URL", "staging", true),
            ("SLACK_BOT_TOKEN", "production", false),
        ] {
            w.seed(KEYS, json!({ "name": name, "environment": environment, "service": "api", "required": true, "present": present })).await;
        }
        look(&w.h.records).await.unwrap();
        let db = told(&w.h.records, "database").await;
        assert_eq!(db[0]["orgId"], PLATFORM);
        let row = &db[0]["data"]["rows"][0];
        assert!(row["v"]["records"].as_f64() > Some(0.0), "{row}");
        assert!(row["parts"][0]["v"]["data"].is_number(), "{row}");
        let keys = told(&w.h.records, KEYS).await;
        assert_eq!(keys[0]["orgId"], ORG);
        let row = &keys[0]["data"]["rows"][0];
        // The key of an outside service is counted as a key but never as missing.
        assert_eq!(row["v"], json!({ "keys": 4, "set": 2, "missing": 1 }));
        assert_eq!(
            row["parts"][0],
            json!({ "name": "api / production", "v": { "keys": 3, "set": 1, "missing": 1 } })
        );
        assert!(!keys[0].to_string().contains("REDIS_URL"));
        w.h.drop().await;
    }

    #[tokio::test]
    async fn analytics_hears_the_machines_month_when_it_starts() {
        let machine = Machine(server::tests::pretend);
        let w = world_with(Tech::default(), true).await;
        keep(&w.h.records, &machine).await.unwrap();
        keep(&w.h.records, &Machine(|_| None)).await.unwrap();
        let first = told(&w.h.records, "server").await;
        assert_eq!(first.len(), 1);
        assert_eq!(first[0]["data"]["rows"][0]["v"]["memory"], 75.0);
        let asks = |who: &str| {
            let kind = portal_engine::setup::SNAPSHOT_REQUEST;
            Envelope::new(kind, who, "", "", 0, json!({}))
        };
        w.h.send(asks("crm")).await;
        assert_eq!(told(&w.h.records, "server").await.len(), 1);
        w.h.send(asks(LISTENER)).await;
        let all = told(&w.h.records, "server").await;
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["data"]["rows"], all[1]["data"]["rows"]);
        assert_eq!(told(&w.h.records, "database").await.len(), 1);
        w.h.drop().await;
    }

    #[tokio::test]
    async fn without_events_nothing_is_told() {
        let w = world_with(Tech::default(), false).await;
        look(&w.h.records).await.unwrap();
        assert!(told(&w.h.records, "database").await.is_empty());
        w.h.drop().await;
    }
}
