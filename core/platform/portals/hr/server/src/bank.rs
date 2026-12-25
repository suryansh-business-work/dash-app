//! Bank account numbers are sealed at rest (`portal_engine::seal`, AES-256-GCM under `HR_SEAL_KEY`) in the
//! `_bank_vault` collection, bound to the organization, module and record. Records keep only the masked tail
//! (`•••• 9012`): the employee's `bankAccountMasked`, a bank change's `accountNumber`. Owners and admins of the
//! organization (and platform admins) can reveal the full number; every reveal is written to `_bank_reveals`
//! and, when there is an employee record, to its history (an event the Logs portal keeps).

use crate::rules::employee::masked_account;
use crate::rules::now;
use crate::store::{self, employee_by_email, history, opt, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::{AppState, limited};
use portal_engine::records::{Actor, Records};
use portal_engine::seal::{Sealer, bank_transit_place, is_plain_number as is_plain};
use portal_engine::vault;
use serde_json::{Map, Value, json};

/// The environment variable holding the sealing key (32 random bytes, base64).
pub const KEY_VAR: &str = "HR_SEAL_KEY";
/// The Employee portal's bank changes; a reaction turns each into a `bank-requests` record.
pub const CHANGE_EVENT: &str = "employee.bank-changes.created";
/// Its later changes: the employee may take a change back while HR has not decided.
pub const CHANGE_UPDATED: &str = "employee.bank-changes.updated";

fn sealing_failed(e: &str) -> ApiError {
    ApiError::internal(&format!("bank details: {e}"))
}

/// Seals `number` for the record `id` of `module`, replacing what was sealed before.
pub async fn put(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    module: &str,
    id: &str,
    number: &str,
) -> ApiResult<()> {
    vault::put(&records.db, sealer, org, module, id, number).await
}

/// The full account number sealed for the record, if any.
pub async fn number(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    module: &str,
    id: &str,
) -> ApiResult<Option<String>> {
    vault::number(&records.db, sealer, org, module, id).await
}

/// The employee took a bank change back: HR's copy closes with it, unless HR decided first.
pub async fn on_withdrawn(records: &Records, ev: &Envelope, actor: &Actor) -> ApiResult<()> {
    if ev.data["values"]["status"] != "withdrawn" {
        return Ok(());
    }
    let id = ev.data["id"].as_str().unwrap_or_default();
    let source = format!("employee.bank-changes:{id}");
    let found = records
        .find_by_source(&ev.org_id, "bank-requests", &source)
        .await?;
    let Some(req) = found.filter(|r| s(&r.values, "status") == "pending") else {
        return Ok(());
    };
    let mut patch = Map::new();
    patch.insert("status".into(), json!("withdrawn"));
    store::save(records, &ev.org_id, "bank-requests", &req, patch, actor).await?;
    Ok(())
}

/// After the reaction saved a new bank change (the masked number): opens the number the Employee portal sealed for HR
/// and keeps it in the vault. A change sent in plain text by an earlier version is sealed and masked here.
pub async fn on_change(
    records: &Records,
    sealer: &Sealer,
    transit: &Sealer,
    ev: &Envelope,
) -> ApiResult<()> {
    let Some(src) = ev.data.get("id").and_then(Value::as_str) else {
        return Ok(());
    };
    let source = format!("employee.bank-changes:{src}");
    let Some(req) = records
        .find_by_source(&ev.org_id, "bank-requests", &source)
        .await?
    else {
        return Ok(());
    };
    let sent = |k: &str| {
        ev.data
            .pointer(&format!("/values/{k}"))
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let sealed = sent("accountSealed");
    if !sealed.is_empty() {
        let plain = transit
            .open_text(sealed, &bank_transit_place(&ev.org_id, sent("employee")))
            .map_err(|e| sealing_failed(&e))?;
        return put(
            records,
            sealer,
            &ev.org_id,
            "bank-requests",
            &req.id,
            &plain,
        )
        .await;
    }
    let plain = s(&req.values, "accountNumber").to_owned();
    if !is_plain(&plain) {
        return Ok(());
    }
    put(
        records,
        sealer,
        &ev.org_id,
        "bank-requests",
        &req.id,
        &plain,
    )
    .await?;
    let mut patch = Map::new();
    patch.insert("accountNumber".into(), json!(masked_account(&plain)));
    let actor = Actor {
        email: crate::SYSTEM.into(),
        hops: ev.hops + 1,
    };
    store::save(records, &ev.org_id, "bank-requests", &req, patch, &actor).await?;
    Ok(())
}

/// The account number of a bank change: sealed, or (a record saved before sealing) the plain value.
pub async fn request_number(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    id: &str,
    values: &Map<String, Value>,
) -> ApiResult<String> {
    if let Some(n) = number(records, sealer, org, "bank-requests", id).await? {
        return Ok(n);
    }
    let plain = s(values, "accountNumber");
    if is_plain(plain) {
        Ok(plain.to_owned())
    } else {
        Err(store::conflict(
            "The full account number of this request is not on file; ask for the change again",
        ))
    }
}

/// Seals plain numbers left by earlier versions: `employees.bankAccountNumber` and digits in a bank change's
/// `accountNumber`. Runs at start, before the API serves.
pub async fn migrate(records: &Records, sealer: &Sealer) -> ApiResult<usize> {
    let mut moved = 0;
    let emps: Vec<Document> = records
        .coll("employees")
        .find(doc! { "values.bankAccountNumber": { "$exists": true } })
        .await?
        .try_collect()
        .await?;
    for d in emps {
        let (Ok(id), Ok(org)) = (d.get_str("_id"), d.get_str("orgId")) else {
            continue;
        };
        let plain = d
            .get_document("values")
            .ok()
            .and_then(|v| v.get_str("bankAccountNumber").ok())
            .unwrap_or_default()
            .to_owned();
        let mut set = doc! {};
        if is_plain(&plain) {
            put(records, sealer, org, "employees", id, &plain).await?;
            set.insert("values.bankAccountMasked", masked_account(&plain));
        }
        let mut update = doc! { "$unset": { "values.bankAccountNumber": "" } };
        if !set.is_empty() {
            update.insert("$set", set);
        }
        records
            .coll("employees")
            .update_one(doc! { "_id": id }, update)
            .await?;
        moved += 1;
    }
    let reqs: Vec<Document> = records
        .coll("bank-requests")
        .find(doc! { "values.accountNumber": { "$regex": "^[0-9]+$" } })
        .await?
        .try_collect()
        .await?;
    for d in reqs {
        let (Ok(id), Ok(org)) = (d.get_str("_id"), d.get_str("orgId")) else {
            continue;
        };
        let plain = d
            .get_document("values")
            .ok()
            .and_then(|v| v.get_str("accountNumber").ok())
            .unwrap_or_default()
            .to_owned();
        put(records, sealer, org, "bank-requests", id, &plain).await?;
        records
            .coll("bank-requests")
            .update_one(
                doc! { "_id": id },
                doc! { "$set": { "values.accountNumber": masked_account(&plain) } },
            )
            .await?;
        moved += 1;
    }
    Ok(moved)
}

/// The signed-in HR person (as `desk_user`); everyone else gets 403.
async fn revealer(st: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Actor> {
    let (user, access) = st.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(
            "Only HR (the organization's owners, admins and HR managers) can see full bank account numbers.",
        ));
    }
    Ok(Actor::person(&user.email))
}

/// `POST /o/{org}/hr/bank-requests/{id}/proof`: the proof of a bank change. Who looked at it stays on the request and
/// in the person's history.
pub async fn show_proof(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = revealer(&st, &headers, &org).await?;
    let records = &st.records;
    let req = store::live(records, &org, "bank-requests", &id, "No such bank change.").await?;
    let Some(url) = opt(&req.values, "proofUrl").map(str::to_owned) else {
        return Err(ApiError::not_found("No proof was attached."));
    };
    let seen = json!({ "by": actor.email, "at": now() });
    let mut patch = Map::new();
    let views = store::push_json(req.values.get("proofViews"), seen);
    patch.insert("proofViews".into(), views.clone());
    store::save(records, &org, "bank-requests", &req, patch, &actor).await?;
    if let Some(emp) = employee_by_email(records, &org, s(&req.values, "employee")).await? {
        let what = format!("Proof of a requested bank change viewed by {}", actor.email);
        history(
            records,
            &org,
            &emp.id,
            "bank-revealed",
            &what,
            None,
            None,
            &[],
            &actor,
        )
        .await?;
    }
    Ok(Json(json!({ "proofUrl": url, "proofViews": views })))
}

/// Writes the reveal to `_bank_reveals` and, when there is one, the employee's history.
async fn audit(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    employee_id: Option<&str>,
    actor: &Actor,
) -> ApiResult<()> {
    vault::revealed(&records.db, org, module, id, &actor.email).await?;
    if let Some(emp) = employee_id {
        let what = if module == "employees" {
            "the account on file"
        } else {
            "a requested bank change"
        };
        history(
            records,
            org,
            emp,
            "bank-revealed",
            &format!("Full account number of {what} viewed by {}", actor.email),
            None,
            None,
            &[],
            actor,
        )
        .await?;
    }
    Ok(())
}

/// `POST /o/{org}/hr/employees/{id}/bank/reveal`: the employee's full account number.
pub async fn reveal_employee(
    State(st): State<AppState>,
    axum::Extension(sealer): axum::Extension<Sealer>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = revealer(&st, &headers, &org).await?;
    let records = &st.records;
    let emp = store::employee(records, &org, &id).await?;
    let number = number(records, &sealer, &org, "employees", &id)
        .await?
        .ok_or_else(|| ApiError::not_found("No bank account number is on file."))?;
    audit(records, &org, "employees", &id, Some(&id), &actor).await?;
    let v = &emp.values;
    Ok(Json(json!({
        "accountNumber": number, "accountName": opt(v, "bankAccountName"), "ifsc": opt(v, "ifsc"),
        "bankName": opt(v, "bankName"), "masked": opt(v, "bankAccountMasked"),
    })))
}

/// `POST /o/{org}/hr/bank-requests/{id}/reveal`: the full account number of a bank change.
pub async fn reveal_request(
    State(st): State<AppState>,
    axum::Extension(sealer): axum::Extension<Sealer>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = revealer(&st, &headers, &org).await?;
    let records = &st.records;
    let req = store::live(records, &org, "bank-requests", &id, "No such bank change.").await?;
    let number = request_number(records, &sealer, &org, &id, &req.values).await?;
    let emp = employee_by_email(records, &org, s(&req.values, "employee")).await?;
    audit(
        records,
        &org,
        "bank-requests",
        &id,
        emp.as_ref().map(|e| e.id.as_str()),
        &actor,
    )
    .await?;
    Ok(Json(json!({ "accountNumber": number })))
}
