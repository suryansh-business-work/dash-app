//! Paired devices: a tablet or phone at the counter. A manager asks for a one-time code, the device sends it once and
//! keeps the token it gets back; every call of the device carries that token, and revoking the device ends it at once.
//! Only hashes are kept: of the code (until it is used or expires) and of the token.

use crate::activity;
use crate::desk::{Desk, bad, now_iso, now_ms, refuse, text, values};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

pub const MODULE: &str = "devices";
/// A code can be used for a quarter of an hour.
const CODE_MS: i64 = 15 * 60_000;

fn code_hash(org: &str, code: &str) -> String {
    token_hash(&format!("pos-code:{org}:{}", code.trim().to_uppercase()))
}

fn digits() -> String {
    let n = uuid::Uuid::new_v4().as_u128() % 100_000_000;
    format!("{n:08}")
}

/// Starts pairing: a record waiting for its code. The code is shown once and never again.
/// A kitchen display may be tied to one `station`.
pub async fn start(
    d: &Desk<'_>,
    name: &str,
    kind: &str,
    register: &str,
    station: &str,
) -> ApiResult<Value> {
    d.boss_only("pair a device")?;
    if name.trim().is_empty() {
        return Err(bad("name", "Name the device so you know it again."));
    }
    if !register.is_empty() && d.maybe("registers", register).await?.is_none() {
        return Err(bad("register", "Choose a register that exists."));
    }
    let code = digits();
    let v = values(
        json!({ "name": name.trim(), "kind": if kind.is_empty() { "counter" } else { kind }, "register": register, "status": "waiting", "station": station }),
    );
    let rec = d.make(MODULE, &v, None).await?;
    let held = doc! { "codeHash": code_hash(d.org, &code), "codeUntil": now_ms() + CODE_MS };
    d.put_detail(MODULE, &rec.id, held).await?;
    activity::note(
        d,
        "devices",
        &format!("Started pairing {}", name.trim()),
        &rec.id,
    )
    .await;
    Ok(
        json!({ "id": rec.id, "code": code, "expiresInMinutes": CODE_MS / 60_000, "values": rec.values }),
    )
}

/// Pairs with a code: returns the device's token, which is never kept as it is. Wrong, used and old codes look alike.
pub async fn pair(d: &Desk<'_>, code: &str) -> ApiResult<Value> {
    let wrong = || {
        ApiError::new(
            axum::http::StatusCode::UNAUTHORIZED,
            "This code is not right, or it has expired.",
        )
    };
    if code.trim().is_empty() {
        return Err(wrong());
    }
    let found = d
        .r
        .coll(MODULE)
        .find_one(doc! { "orgId": d.org, "deletedAt": mongodb::bson::Bson::Null, "values.status": "waiting", "detail.codeHash": code_hash(d.org, code) })
        .await?;
    let Some(raw) = found else {
        return Err(wrong());
    };
    let until = raw
        .get_document("detail")
        .ok()
        .and_then(|x| x.get_i64("codeUntil").ok())
        .unwrap_or(0);
    if until < now_ms() {
        return Err(wrong());
    }
    let rec = RecordView::from_doc(&raw);
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let done = d
        .change(
            MODULE,
            &rec,
            values(json!({ "status": "paired", "pairedAt": now_iso(), "seenAt": now_iso() })),
        )
        .await?;
    d.put_detail(MODULE, &rec.id, doc! { "tokenHash": token_hash(&token) })
        .await?;
    Ok(
        json!({ "token": token, "device": done.id, "name": text(&done.values, "name"), "register": text(&done.values, "register") }),
    )
}

/// The device a token belongs to, noting that it was seen. A revoked or unknown token is refused.
pub async fn known(d: &Desk<'_>, token: &str) -> ApiResult<RecordView> {
    let no = || {
        ApiError::new(
            axum::http::StatusCode::UNAUTHORIZED,
            "This device is not paired (any more). Pair it again.",
        )
    };
    if token.is_empty() {
        return Err(no());
    }
    let found = d
        .r
        .coll(MODULE)
        .find_one(doc! { "orgId": d.org, "deletedAt": mongodb::bson::Bson::Null, "values.status": "paired", "detail.tokenHash": token_hash(token) })
        .await?;
    let rec = RecordView::from_doc(&found.ok_or_else(no)?);
    // Looked at once a minute is enough to tell a device is alive.
    let stale = text(&rec.values, "seenAt") < &*minute_ago();
    if stale {
        return d
            .change(MODULE, &rec, values(json!({ "seenAt": now_iso() })))
            .await
            .or(Ok(rec));
    }
    Ok(rec)
}

fn minute_ago() -> String {
    let at = mongodb::bson::DateTime::from_millis(now_ms() - 60_000);
    at.try_to_rfc3339_string()
        .unwrap_or_default()
        .chars()
        .take(19)
        .collect::<String>()
        + "Z"
}

/// Ends a device's pairing; its token stops working at once.
pub async fn revoke(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    d.boss_only("revoke a device")?;
    let rec = d.get(MODULE, id).await?;
    if text(&rec.values, "status") == "revoked" {
        return Err(refuse("This device was already revoked."));
    }
    let done = d
        .change(MODULE, &rec, values(json!({ "status": "revoked" })))
        .await?;
    d.put_detail(MODULE, id, Document::new()).await?;
    let said = format!("Revoked {}", text(&done.values, "name"));
    activity::note(d, "devices", &said, id).await;
    Ok(done)
}
