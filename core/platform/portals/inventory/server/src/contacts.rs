//! People of a supplier who may sign in at `/s/{org}`: an owner or admin invites them, a code sent to their email lets them
//! in, and taking them off ends it at once. They are nobody in the Customers portal: codes, sessions and the cookie are this
//! portal's own.

use crate::kit::{Get, conflict, find, invalid, locked, must, notice, now_ms, patch, stamp, vals};
use axum::http::{HeaderMap, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::auth::cookie;
use portal_engine::config::portal_url;
use portal_engine::customer::{check_code, fingerprint, new_code, new_key, use_code};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::org_name;
use portal_engine::values::is_email;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

const CODES: &str = "_inventory_supplier_codes";
const SESSIONS: &str = "_inventory_supplier_sessions";
pub const DAYS: i64 = 30;

fn sessions(db: &Database) -> mongodb::Collection<Document> {
    db.collection(SESSIONS)
}

/// Old codes and sessions go by themselves.
pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    for name in [CODES, SESSIONS] {
        let over = IndexOptions::builder().expire_after(Duration::ZERO).build();
        let index = IndexModel::builder()
            .keys(doc! { "expireAt": 1 })
            .options(over)
            .build();
        let coll = records.db.collection::<Document>(name);
        coll.create_index(index).await?;
    }
    Ok(())
}

/// Where suppliers of an organization sign in.
pub fn link(org: &str) -> String {
    format!("{}/s/{org}", portal_url("inventory"))
}

pub fn cookie_name(org: &str) -> String {
    format!("supplier_session_{org}")
}

/// The app of the supplier, as records name who changed them.
pub fn app() -> Actor {
    Actor::person("supplier@inventory")
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Invite {
    pub name: String,
    pub email: String,
}

/// The people of a supplier who may sign in.
pub async fn of_supplier(records: &Records, org: &str, id: &str) -> ApiResult<Vec<RecordView>> {
    let open = json!({ "supplier": id, "status": { "$ne": "removed" } });
    find(records, org, "supplier-contacts", open).await
}

fn address(raw: &str) -> ApiResult<String> {
    let email = raw.trim().to_lowercase();
    if is_email(&email) {
        Ok(email)
    } else {
        Err(invalid("email", "Enter an email address."))
    }
}

async fn by_email(records: &Records, org: &str, email: &str) -> ApiResult<Option<RecordView>> {
    let same = json!({ "email": email });
    let found = find(records, org, "supplier-contacts", same).await?;
    Ok(found.into_iter().next())
}

/// Lets a person of the supplier in, and writes them where to go. An address belongs to one supplier.
pub async fn invite(
    records: &Records,
    org: &str,
    supplier: &str,
    i: &Invite,
    who: &Actor,
) -> ApiResult<RecordView> {
    let name = i.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(invalid("name", "Write their name, up to 100 letters."));
    }
    let email = address(&i.email)?;
    let supplier = must(records, org, "suppliers", supplier).await?;
    let made = locked(records, org, &format!("contact:{email}"), async {
        let v = vals(json!({
            "name": name, "email": email, "supplier": supplier.id, "status": "invited", "invitedAt": stamp(now_ms()), "invitedBy": who.email,
        }));
        match by_email(records, org, &email).await? {
            Some(c) if c.s("status") == "removed" => {
                patch(records, org, "supplier-contacts", &c.id, &v, who).await
            }
            Some(_) => Err(invalid("email", "This address is invited already.")),
            None => records.create(org, "supplier-contacts", &v, None, who).await,
        }
    })
    .await?;
    welcome(records, org, &made).await?;
    Ok(made)
}

async fn welcome(records: &Records, org: &str, c: &RecordView) -> ApiResult<()> {
    let us = org_name(&records.db, org).await?;
    let body = format!(
        "Hello {},\n\n{us} invites you to see its purchase orders, confirm them and send your invoices.\n\nSign in with this email address: {}\nYou get a code by email each time. There is no password.",
        c.s("name"),
        link(org)
    );
    let subject = format!("Purchase orders of {us}");
    let to = ("email", c.s("email"));
    notice(records, org, to, "invite", (&subject, &body), json!({})).await
}

/// The invitation once more.
pub async fn again(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let c = must(records, org, "supplier-contacts", id).await?;
    if c.s("status") == "removed" {
        return Err(conflict("They were removed. Invite them as a new person."));
    }
    let v = vals(json!({ "invitedAt": stamp(now_ms()), "invitedBy": who.email }));
    let c = patch(records, org, "supplier-contacts", id, &v, who).await?;
    welcome(records, org, &c).await?;
    Ok(c)
}

/// They are out: every request looks the contact up, and their sessions are gone too.
pub async fn remove(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let v = vals(json!({ "status": "removed" }));
    let c = patch(records, org, "supplier-contacts", id, &v, who).await?;
    let theirs = doc! { "orgId": org, "contact": id };
    sessions(&records.db).delete_many(theirs).await?;
    Ok(c)
}

/// The contact with its supplier, when both may still come in.
async fn allowed(
    records: &Records,
    org: &str,
    c: Option<RecordView>,
) -> ApiResult<Option<(RecordView, RecordView)>> {
    let Some(c) = c.filter(|c| c.deleted_at.is_none() && c.s("status") != "removed") else {
        return Ok(None);
    };
    let supplier = records.get(org, "suppliers", c.s("supplier")).await?;
    let open =
        |s: &RecordView| s.deleted_at.is_none() && s.values.get("active") != Some(&json!(false));
    Ok(supplier.filter(open).map(|s| (c, s)))
}

/// Sends a code. An address nobody invited gets none, and the answer does not say so.
pub async fn send_code(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let email = address(email)?;
    let code = new_code(records, CODES, org, &email).await?;
    let known = by_email(records, org, &email).await?;
    if allowed(records, org, known).await?.is_none() {
        return Ok(());
    }
    let body = format!("{code} is your sign-in code. It works for 10 minutes. Do not share it.");
    let text = ("Your sign-in code", body.as_str());
    notice(records, org, ("email", &email), "code", text, json!({})).await
}

/// Signs a contact in; the answer is the key for their browser.
pub async fn sign_in(records: &Records, org: &str, email: &str, code: &str) -> ApiResult<String> {
    let email = address(email)?;
    let wrong = || invalid("code", "This code is wrong or too old. Ask for a new one.");
    let id = check_code(records, CODES, org, &email, code).await?;
    let known = by_email(records, org, &email).await?;
    let (contact, _) = allowed(records, org, known).await?.ok_or_else(wrong)?;
    if !use_code(records, CODES, id).await? {
        return Err(wrong());
    }
    let key = new_key();
    let until = now_ms() + DAYS * 86_400_000;
    let row = doc! {
        "_id": format!("{org}:{}", fingerprint(&key)), "orgId": org, "contact": &contact.id, "until": until, "expireAt": DateTime::from_millis(until),
    };
    sessions(&records.db).insert_one(row).await?;
    let v = vals(json!({ "status": "active", "signedInAt": stamp(now_ms()) }));
    patch(records, org, "supplier-contacts", &contact.id, &v, &app()).await?;
    Ok(key)
}

/// Whoever is signed in: the contact and the supplier they work for.
pub struct Signed {
    pub contact: RecordView,
    pub supplier: RecordView,
}

impl Signed {
    /// `Ida (ida@farm.test)`.
    pub fn who(&self) -> String {
        format!("{} ({})", self.contact.s("name"), self.contact.s("email"))
    }
}

fn session_id(h: &HeaderMap, org: &str) -> Option<String> {
    let key = cookie(h, &cookie_name(org)).filter(|k| k.len() >= 40)?;
    Some(format!("{org}:{}", fingerprint(key)))
}

pub async fn signed_in(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Signed> {
    let gone = || ApiError::new(StatusCode::UNAUTHORIZED, "Sign in again.");
    let id = session_id(h, org).ok_or_else(gone)?;
    let mine = doc! { "_id": id, "orgId": org, "until": { "$gt": now_ms() } };
    let row = sessions(&st.records.db).find_one(mine).await?;
    let row = row.ok_or_else(gone)?;
    let contact = row.get_str("contact").unwrap_or_default();
    let contact = st.records.get(org, "supplier-contacts", contact).await?;
    let both = allowed(&st.records, org, contact).await?;
    let (contact, supplier) = both.ok_or_else(gone)?;
    Ok(Signed { contact, supplier })
}

pub async fn sign_out(records: &Records, h: &HeaderMap, org: &str) -> ApiResult<()> {
    if let Some(id) = session_id(h, org) {
        sessions(&records.db).delete_one(doc! { "_id": id }).await?;
    }
    Ok(())
}
