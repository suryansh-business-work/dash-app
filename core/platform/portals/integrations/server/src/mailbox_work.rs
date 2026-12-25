//! The mailboxes as Communications manages them (`mailbox.*` requests, see [`crate::asks`]): which inboxes are
//! connected and how reading them goes, signing in to one, adding another through the same developer app, and
//! disconnecting one. The app's keys and the tokens stay here; what a person gets is the address of the provider's
//! own sign-in page, and only that person can end the sign-in (see `callback` in `routes.rs`).

use crate::Integrations;
use crate::asks::shared;
use crate::http::{Ctx, truncate};
use crate::mailbox::{self, SETTING};
use crate::mailbox_own;
use crate::oauth::{self, Start};
use crate::store::{self, Conn, Status};
use crate::warmup;
use crate::webhooks::expiry;
use crate::whatsapp_work::{arg, iso};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

/// The portal a sign-in can begin in, and its page the browser goes back to.
pub const FROM: &str = "communications";
pub const PAGE: &str = "mailboxes";
const MOST: u64 = 50;
/// What another mailbox takes along from the connection it is added like: the developer app.
const APP: [&str; 2] = ["client_id", "tenant"];

/// The mailboxes of the organization; those of its people are [`mailbox_own`]'s.
pub(crate) fn mine(org: &str) -> Document {
    let mut filter = shared(org);
    filter.insert("owner", doc! { "$exists": false });
    // An SMTP connection is a mailbox only when it says where to read.
    let web = doc! { "provider": { "$in": [mailbox::PROVIDERS[0], mailbox::PROVIDERS[1]] } };
    let imap = doc! { "provider": mailbox::SMTP, "config.imap_host": { "$nin": ["", null] } };
    filter.insert("$and", vec![doc! { "$or": [web, imap] }]);
    filter
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

async fn opened(
    ext: &Integrations,
    records: &Records,
    org: &str,
    id: String,
) -> Result<(Document, Conn), String> {
    let mut filter = mine(org);
    filter.insert("_id", id);
    let found = store::coll(&records.db).find_one(filter).await;
    let d = found
        .map_err(text)?
        .ok_or("This mailbox is no longer in Integrations.")?;
    let conn = store::open(&ext.vault, &d)?;
    Ok((d, conn))
}

fn is_added(d: &Document) -> bool {
    d.get_str("madeBy") == Ok(FROM) || d.contains_key("owner")
}

fn is_busy(d: &Document) -> bool {
    let mail = d.get_document("mail").ok();
    mail.and_then(|m| m.get_datetime("busyUntil").ok())
        .is_some_and(|t| *t > DateTime::now())
}

/// One mailbox as Communications shows it.
fn account(ext: &Integrations, d: &Document) -> Result<Value, String> {
    let conn = store::open(&ext.vault, d)?;
    let empty = Document::new();
    let mail = d.get_document("mail").unwrap_or(&empty);
    let status = d.get_str("status").unwrap_or_default();
    let state = if !d.get_bool("active").unwrap_or(true) {
        "off"
    } else if conn.provider.id != mailbox::SMTP && conn.secret("access_token").is_empty() {
        "disconnected"
    } else if status == Status::Connected.as_str() {
        "connected"
    } else {
        "error"
    };
    let problem = match state {
        "off" => "It is switched off in Integrations.",
        "error" => d
            .get_str("statusMessage")
            .unwrap_or("It needs a look in Integrations."),
        _ => "",
    };
    let error = mail.get_str("error").unwrap_or_default();
    Ok(json!({
        "id": conn.id, "name": conn.name, "provider": conn.provider.name, "kind": conn.provider.id,
        "address": mailbox::address(&conn), "state": state, "problem": problem, "reads": mailbox::on(&conn),
        "reading": is_busy(d), "lastReadAt": iso(mail, "at"), "lastError": error, "connectedAt": iso(d, "signedInAt"),
        "added": is_added(d), "warmup": warmup::state(&conn),
    }))
}

async fn accounts(ext: &Integrations, records: &Records, org: &str) -> Result<Value, String> {
    let found = store::coll(&records.db)
        .find(mine(org))
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await;
    let all: Vec<Document> = found.map_err(text)?.try_collect().await.map_err(text)?;
    Ok(json!({ "items": accounts_of(ext, &all) }))
}

pub(crate) fn accounts_of(ext: &Integrations, all: &[Document]) -> Vec<Value> {
    all.iter().filter_map(|d| account(ext, d).ok()).collect()
}

/// Does the person want the permission for email warm-up too? Only a Gmail mailbox can have it.
fn wants_warmup(args: &Value, conn: &Conn) -> Result<bool, String> {
    if args["warmup"] != true {
        return Ok(false);
    }
    if conn.provider.id != "gmail" {
        return Err("Email warm-up works with Gmail mailboxes only.".into());
    }
    Ok(true)
}

/// The address of the provider's sign-in page, asking for what reading the inbox needs, and for warm-up when asked. The
/// mailbox of a person asks for sending only.
pub(crate) async fn sign_in(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    by: &str,
    warmup: bool,
) -> Result<String, String> {
    let mut asking = conn.clone();
    let own = conn.owned;
    if !own && !mailbox::on(&asking) {
        asking.config.insert(SETTING.into(), json!("yes"));
    }
    if warmup {
        asking.config.insert(warmup::SETTING.into(), json!("yes"));
    }
    let start = Start {
        by,
        redirect: &oauth::redirect_uri(&ext.origin),
        from: if own { mailbox_own::FROM } else { FROM },
        warmup,
    };
    oauth::begin(&ext.vault, &records.db, &asking, &start).await
}

async fn connect(
    ext: &Integrations,
    records: &Records,
    (d, conn): (Document, Conn),
    args: &Value,
    by: &str,
) -> Result<Value, String> {
    if !d.get_bool("active").unwrap_or(true) {
        return Err("It is switched off in Integrations: switch it on there first.".into());
    }
    let warmup = wants_warmup(args, &conn)?;
    let url = sign_in(ext, records, &conn, by, warmup).await?;
    Ok(json!({ "id": conn.id, "url": url }))
}

/// Another mailbox through the developer app of a connection there is; of the person themselves when `own`.
pub(crate) async fn add_like(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
    by: &str,
    own: bool,
) -> Result<Conn, String> {
    let (source, like) = opened(ext, records, org, arg(args, "like")).await?;
    let name = arg(args, "name");
    if name.is_empty() || name.len() > 80 {
        return Err("Give the mailbox a name (up to 80 characters).".into());
    }
    wants_warmup(args, &like)?;
    if like.cfg("client_id").is_empty() || like.secret("client_secret").is_empty() {
        return Err("That connection has no app of its own to sign in through.".into());
    }
    let coll = store::coll(&records.db);
    if !own && coll.count_documents(mine(org)).await.map_err(text)? >= MOST {
        return Err(format!("An organization has at most {MOST} mailboxes."));
    }
    let mut config = Map::new();
    for k in APP {
        if let Some(v) = like.config.get(k) {
            config.insert(k.into(), v.clone());
        }
    }
    let mut secrets = Map::new();
    secrets.insert("client_secret".into(), json!(like.secret("client_secret")));
    let shared = source.get_array("portals").ok().filter(|_| !own);
    let portals: Vec<String> = shared
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let draft = store::Draft {
        org,
        provider: like.provider,
        name: &name,
        config: &config,
        portals: &portals,
        notes: "",
        active: true,
        by,
    };
    let mut d = store::draft_doc(&ext.vault, &draft, &secrets)?;
    if own {
        d.insert("slot", mailbox_own::SLOT);
        d.insert("owner", by);
    } else {
        d.insert("madeBy", FROM);
    }
    coll.insert_one(&d).await.map_err(text)?;
    store::open(&ext.vault, &d)
}

async fn add(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
    by: &str,
) -> Result<Value, String> {
    let conn = add_like(ext, records, org, args, by, false).await?;
    let warmup = wants_warmup(args, &conn)?;
    let url = sign_in(ext, records, &conn, by, warmup).await?;
    Ok(json!({ "id": conn.id, "url": url }))
}

/// The inbox is left alone from now on; the sign-in stays, for what is sent through it.
async fn stop(records: &Records, conn: &Conn) -> Result<Value, String> {
    let change = doc! { "$set": { format!("config.{SETTING}"): "no", "updatedAt": store::now() }, "$unset": { "mail": "" }, "$inc": { "version": 1_i64 } };
    store::coll(&records.db)
        .update_one(doc! { "_id": &conn.id, "org": &conn.org }, change)
        .await
        .map_err(text)?;
    Ok(json!({ "stopped": true }))
}

/// Others that are signed in to the same account.
async fn others(db: &Database, conn: &Conn) -> Result<Vec<Document>, String> {
    let name = conn.account("name");
    if name.is_empty() {
        return Ok(Vec::new());
    }
    let same = doc! {
        "org": &conn.org, "provider": &conn.provider.id, "_id": { "$ne": &conn.id }, "account.name": name,
        "status": { "$ne": Status::NeedsAuthorization.as_str() },
    };
    let found = store::coll(db).find(same).await.map_err(text)?;
    found.try_collect().await.map_err(text)
}

/// Why a mailbox that was just signed in to is not connected: it is there already, and would be read twice.
pub async fn twin(db: &Database, d: &Document, conn: &Conn) -> Option<String> {
    let all = others(db, conn).await.unwrap_or_default();
    // The same account may be the organization's and somebody's own.
    let name = all
        .iter()
        .find(|o| o.get_str("owner").ok() == d.get_str("owner").ok())?
        .get_str("name")
        .unwrap_or_default();
    Some(format!(
        "{} is connected already, as \"{name}\".",
        conn.account("name")
    ))
}

/// What a finished sign-in changes. Another account than before is read from now on only.
pub fn signed_in(before: &Document, conn: &Conn, pending: &Document) -> Document {
    let mut set = doc! { "status": Status::Connected.as_str(), "statusMessage": Bson::Null, "signedInAt": store::now() };
    if pending.get_str("from") == Ok(FROM) {
        let sorts = conn.cfg(SETTING) == mailbox::SORT;
        let reads = if sorts { mailbox::SORT } else { "yes" };
        set.insert(format!("config.{SETTING}"), reads);
    }
    if pending.get_bool("warmup") == Ok(true) {
        set.insert(format!("config.{}", warmup::SETTING), "yes");
    }
    let was = before.get_document("account").ok();
    let same = was.and_then(|a| a.get_str("name").ok()) == Some(conn.account("name").as_str());
    // What went wrong before says nothing any more, and the next run need not wait.
    let forget = if same {
        doc! { "mail.error": "", "mail.nextAt": "" }
    } else {
        doc! { "mail": "" }
    };
    doc! { "$set": set, "$unset": forget }
}

/// Tells Google that the permission is over. Microsoft has no such call for one app.
async fn revoke(ctx: &Ctx, conn: &Conn) -> Result<(), String> {
    let token = [conn.secret("refresh_token"), conn.secret("access_token")]
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or_default();
    let req = ctx
        .http
        .post(ctx.url("https://oauth2.googleapis.com/revoke"))
        .form(&[("token", token)]);
    let res = req.send().await.map_err(text)?;
    // 400: it was over already.
    if res.status().is_success() || res.status() == 400 {
        return Ok(());
    }
    Err(res.status().to_string())
}

/// Ends a sign-in: its tokens go, here and at Google. One that was added from Communications goes with them, one
/// entered in Integrations stays there with its app, not connected.
pub(crate) async fn disconnect(
    ext: &Integrations,
    records: &Records,
    (d, mut conn): (Document, Conn),
) -> Result<Value, String> {
    let coll = store::coll(&records.db);
    let one = doc! { "_id": &conn.id, "org": &conn.org };
    // Who reads it now may renew the token in a moment.
    let mut free = one.clone();
    free.insert(
        "$or",
        vec![
            doc! { "mail.busyUntil": { "$exists": false } },
            doc! { "mail.busyUntil": { "$lte": DateTime::now() } },
        ],
    );
    let claim = doc! { "$set": { "mail.busyUntil": expiry(mailbox::BUSY) } };
    if coll
        .update_one(free, claim)
        .await
        .map_err(text)?
        .matched_count
        == 0
    {
        return Err("It is being read right now. Try again in a minute.".into());
    }
    let signed = !conn.secret("access_token").is_empty();
    let account = match conn.account("name") {
        a if a.is_empty() => "the account".to_owned(),
        a => a,
    };
    let mut note = String::new();
    if signed && conn.provider.id != "gmail" {
        note = format!(
            "Microsoft keeps the permission until {account} removes the app under its account's apps."
        );
    } else if signed && others(&records.db, &conn).await?.is_empty() {
        // Google ends the permission of the app for the account, so not while another connection uses it.
        if let Err(e) = revoke(&ext.ctx, &conn).await {
            let why = truncate(&e, 100);
            note = format!(
                "Google did not confirm it ({why}). Remove the app under the Google account's connections."
            );
        }
    }
    if is_added(&d) {
        coll.delete_one(one).await.map_err(text)?;
        if d.get_bool("isDefault").unwrap_or(false) {
            let slot = d.get_str("slot").unwrap_or_default();
            store::fill_default(&records.db, &conn.org, slot)
                .await
                .map_err(text)?;
        }
        return Ok(json!({ "removed": true, "note": note }));
    }
    for k in ["access_token", "refresh_token", "expires_at", "token_at"] {
        conn.secrets.remove(k);
    }
    conn.account.clear();
    store::save_secrets(&records.db, &ext.vault, &conn)
        .await
        .map_err(text)?;
    let mut over = doc! {
        "$set": { "status": Status::NeedsAuthorization.as_str(), "statusMessage": "Disconnected: press Authorize to sign in again.",
            format!("config.{SETTING}"): "no" },
        "$unset": { "mail": "", "oauth": "", "signedInAt": "" },
    };
    // The permission to change mail goes with the tokens.
    if conn.provider.id == "gmail" {
        over.get_document_mut("$set")
            .map_err(text)?
            .insert(format!("config.{}", warmup::SETTING), "no");
    }
    coll.update_one(one, over).await.map_err(text)?;
    Ok(json!({ "removed": false, "note": note }))
}

pub async fn run(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
    what: &str,
    args: &Value,
) -> Result<Value, String> {
    let (org, by) = (ev.org_id.as_str(), ev.actor.as_str());
    if let Some(work) = what.strip_prefix("own-") {
        return mailbox_own::run(ext, records, ev, work, args).await;
    }
    if let Some(work) = what.strip_prefix("warmup-") {
        return warmup::run(ext, records, org, work, args).await;
    }
    match what {
        "accounts" => return accounts(ext, records, org).await,
        "add" => return add(ext, records, org, args, by).await,
        _ => {}
    }
    let both = opened(ext, records, org, arg(args, "connection")).await?;
    match what {
        "connect" | "disconnect" if both.1.provider.id == mailbox::SMTP => {
            Err("It signs in with a password: change that in Integrations, Connections.".into())
        }
        "connect" => connect(ext, records, both, args, by).await,
        "read" => mailbox::at_once(ext, records, &both.0, &both.1)
            .await
            .map_err(|e| e.message),
        "stop" => stop(records, &both.1).await,
        "disconnect" => disconnect(ext, records, both).await,
        _ => Err("Integrations does not know this request.".into()),
    }
}
