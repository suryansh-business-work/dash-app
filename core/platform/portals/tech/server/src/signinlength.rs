//! How long a sign-in lasts: one setting for the whole server. Accounts live with the super-admin
//! (`core/portal/server/account/signInLength.ts`), which hears of it with `tech.sign-in-length.snapshot`: when it is
//! saved, and again when a portal starts and asks.

use crate::settings::{self, SERVER_PLACE};
use crate::store;
use mongodb::bson::Document;
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde_json::json;

pub const SECTION: &str = "authentication";
const EVENT: &str = "tech.sign-in-length.snapshot";

/// Says what the platform team saved; nothing until then.
pub async fn tell(records: &Records) -> ApiResult<()> {
    let all = store::settings(&records.db, SERVER_PLACE).await?;
    let Some(v) = all.and_then(|mut a| a.remove(SECTION)) else {
        return Ok(());
    };
    let minutes = v["jwtExpiresIn"].as_str().and_then(settings::minutes);
    if minutes.is_none() && v["jwtNoExpiry"] != json!(true) {
        return Ok(());
    }
    let ev = Envelope::new(
        EVENT,
        "tech",
        "platform",
        "",
        0,
        json!({ "minutes": minutes }),
    );
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}
