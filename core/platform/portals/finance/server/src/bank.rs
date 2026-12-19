//! The account numbers money goes to. A withdrawal or a transfer keeps only the last four characters (`•••• 9012`); the
//! full number is sealed under `FINANCE_SEAL_KEY` in the portal's vault (`portal_engine::vault`), so events, the
//! audit log and lists never carry it. An owner or admin can see it to make the payment, and every look is recorded.

use crate::accounts::is_full;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::{Sealer, mask};
use portal_engine::vault;
use serde_json::{Map, Value, json};

/// The environment variable holding the sealing key (32 random bytes, base64).
pub const KEY_VAR: &str = "FINANCE_SEAL_KEY";
const FIELD: &str = "accountNumber";
const MODULES: [&str; 2] = ["withdrawals", "transfers"];

/// Saves a new withdrawal or transfer: the record with the masked number, the full one in the vault.
pub async fn create(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    module: &str,
    values: Map<String, Value>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    create_from(records, sealer, (org, module), values, actor, None).await
}

/// The same for a record made from something said elsewhere: `source` names it, so it is made once.
pub async fn create_from(
    records: &Records,
    sealer: &Sealer,
    (org, module): (&str, &str),
    mut values: Map<String, Value>,
    actor: &Actor,
    source: Option<String>,
) -> ApiResult<RecordView> {
    let plain = values
        .get(FIELD)
        .and_then(Value::as_str)
        .filter(|n| is_full(n))
        .map(str::to_owned);
    if let Some(n) = &plain {
        values.insert(FIELD.into(), json!(mask(n)));
    }
    let values = crate::rules::stamped(module, values, None);
    let saved = records.create(org, module, &values, source, actor).await?;
    if let Some(n) = &plain {
        vault::put(&records.db, sealer, org, module, &saved.id, n).await?;
    }
    Ok(saved)
}

/// Seals the numbers that records kept in full before sealing. Runs at start, before the API serves.
pub async fn migrate(records: &Records, sealer: &Sealer) -> ApiResult<usize> {
    let mut moved = 0;
    for module in MODULES {
        let old: Vec<Document> = records
            .coll(module)
            .find(doc! { "values.accountNumber": { "$regex": "^[0-9]+$" } })
            .await?
            .try_collect()
            .await?;
        for d in &old {
            let (Ok(id), Ok(org)) = (d.get_str("_id"), d.get_str("orgId")) else {
                continue;
            };
            let plain = d
                .get_document("values")
                .and_then(|v| v.get_str(FIELD))
                .unwrap_or_default();
            vault::put(&records.db, sealer, org, module, id, plain).await?;
            records
                .coll(module)
                .update_one(
                    doc! { "_id": id },
                    doc! { "$set": { "values.accountNumber": mask(plain) } },
                )
                .await?;
            moved += 1;
        }
    }
    Ok(moved)
}
