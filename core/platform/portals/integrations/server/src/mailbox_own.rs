//! Mailboxes of people (`mailbox.own-*` requests of Communications): somebody signs in to their own Gmail or Microsoft
//! mailbox through the organization's developer app and sends from it. It is a connection with an `owner` in a slot of
//! its own, so nothing the organization sends goes through it and no list of connections shows it. Only its owner
//! lists, tests, uses or disconnects it, and it goes when they leave the organization. It may send, never read.

use crate::adapters::Outbound;
use crate::mailbox_work::{accounts_of, add_like, disconnect, mine, sign_in};
use crate::store::{self, Conn, Status};
use crate::whatsapp_work::arg;
use crate::{Integrations, dispatch, mailbox, sends};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Value, json};

pub const SLOT: &str = "personal";
/// Where such a sign-in began, and the page of Communications it ends on.
pub const FROM: &str = "communications/own";
pub const PAGE: &str = "my-mailboxes";
const MOST: usize = 5;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn of(org: &str, owner: &str) -> Document {
    doc! { "org": org, "slot": SLOT, "owner": owner.to_lowercase() }
}

async fn all(db: &Database, which: Document) -> Result<Vec<Document>, String> {
    let sort = doc! { "createdAt": 1, "_id": 1 };
    let found = store::coll(db).find(which).sort(sort).await;
    found.map_err(text)?.try_collect().await.map_err(text)
}

fn id(d: &Document) -> &str {
    d.get_str("_id").unwrap_or_default()
}

fn is_signed_in(d: &Document) -> bool {
    d.get_str("status") != Ok(Status::NeedsAuthorization.as_str())
}

/// The mailboxes of a person, and the apps of the organization they can sign in through.
async fn list(ext: &Integrations, db: &Database, org: &str, by: &str) -> Result<Value, String> {
    let own = all(db, of(org, by)).await?;
    // One nobody finished signing in to is no mailbox yet.
    let own: Vec<Document> = own.into_iter().filter(is_signed_in).collect();
    let mut items = accounts_of(ext, &own);
    for (item, d) in items.iter_mut().zip(&own) {
        item["usual"] = json!(d.get_bool("usual").unwrap_or(false));
    }
    let mut apps: Vec<Value> = Vec::new();
    for d in all(db, mine(org)).await? {
        let conn = store::open(&ext.vault, &d)?;
        let known = apps.iter().any(|a| a["kind"] == conn.provider.id.as_str());
        if conn.provider.id != mailbox::SMTP && !conn.cfg("client_id").is_empty() && !known {
            let name = &conn.provider.name;
            apps.push(json!({ "id": conn.id, "kind": conn.provider.id, "name": name }));
        }
    }
    Ok(json!({ "items": items, "apps": apps }))
}

async fn one(db: &Database, org: &str, by: &str, which: String) -> Result<Document, String> {
    let mut filter = of(org, by);
    filter.insert("_id", which);
    let found = store::coll(db).find_one(filter).await.map_err(text)?;
    found.ok_or_else(|| "This mailbox is no longer connected.".into())
}

/// Makes a mailbox the one its owner sends from, or, without `which`, the oldest one when none is.
async fn choose(db: &Database, org: &str, by: &str, which: Option<&str>) -> Result<(), String> {
    let own = all(db, of(org, by)).await?;
    let own: Vec<&Document> = own.iter().filter(|d| is_signed_in(d)).collect();
    let usual = own.iter().find(|d| d.get_bool("usual") == Ok(true));
    let Some(chosen) = which.or_else(|| usual.or(own.first()).map(|d| id(d))) else {
        return Ok(());
    };
    let coll = store::coll(db);
    let mut others = of(org, by);
    others.insert("_id", doc! { "$ne": chosen });
    let off = doc! { "$set": { "usual": false } };
    coll.update_many(others, off).await.map_err(text)?;
    let on = doc! { "$set": { "usual": true } };
    coll.update_one(doc! { "_id": chosen }, on)
        .await
        .map_err(text)?;
    Ok(())
}

/// A sign-in ended well: the first mailbox of a person is the one they send from.
pub async fn signed_in(db: &Database, d: &Document) {
    if let (Ok(org), Ok(owner)) = (d.get_str("org"), d.get_str("owner"))
        && let Err(e) = choose(db, org, owner, None).await
    {
        tracing::warn!(org, error = %e, "choosing the usual mailbox of a person failed");
    }
}

/// The mailbox `owner` sends from.
pub async fn pick(db: &Database, org: &str, owner: &str) -> Result<Document, String> {
    let mut filter = of(org, owner);
    filter.insert("usual", true);
    let found = store::coll(db).find_one(filter).await.map_err(text)?;
    let d = found.ok_or_else(|| {
        format!("{owner} has no mailbox of their own connected: Communications, My mailboxes.")
    })?;
    dispatch::usable(&d, "communications", "Communications", "own mailbox")?;
    Ok(d)
}

/// What Admin says about the people of an organization.
pub fn is_about_people(ev: &Envelope) -> bool {
    [
        "superadmin.member.removed",
        "superadmin.member.email-changed",
    ]
    .contains(&ev.kind.as_str())
}

/// Who leaves the organization takes their mailboxes along; another address to sign in with keeps them.
pub async fn heard(ext: &Integrations, records: &Records, ev: &Envelope) -> Result<(), String> {
    let t = |k: &str| ev.data[k].as_str().unwrap_or_default();
    if ev.kind.ends_with(".email-changed") {
        let to = doc! { "$set": { "owner": t("to").to_lowercase() } };
        let theirs = of(t("org"), t("from"));
        let coll = store::coll(&records.db);
        coll.update_many(theirs, to).await.map_err(text)?;
        return Ok(());
    }
    for d in all(&records.db, of(t("org"), t("email"))).await? {
        let conn = store::open(&ext.vault, &d)?;
        disconnect(ext, records, (d, conn)).await?;
    }
    Ok(())
}

/// A mail to the mailbox itself, sent from it.
async fn test(ext: &Integrations, records: &Records, d: &Document) -> Result<Value, String> {
    let conn: Conn = store::open(&ext.vault, d)?;
    let to = mailbox::address(&conn);
    let out = Outbound::Message {
        to: to.clone(),
        subject: "Your mailbox works".into(),
        body: "<p>This was sent from your own mailbox. Emails you send from it look like this one.</p>".into(),
        template: None,
        params: Vec::new(),
        options: Box::default(),
    };
    let key = uuid::Uuid::new_v4().simple().to_string();
    sends::send_with(ext, records, d, &out, &key)
        .await?
        .result?;
    Ok(json!({ "to": to }))
}

pub async fn run(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
    what: &str,
    args: &Value,
) -> Result<Value, String> {
    let (db, org) = (&records.db, ev.org_id.as_str());
    let by = ev.actor.to_lowercase();
    match what {
        "accounts" => return list(ext, db, org, &by).await,
        "add" => {
            // What was begun and never finished makes room.
            let mut begun = of(org, &by);
            begun.insert("status", Status::NeedsAuthorization.as_str());
            store::coll(db).delete_many(begun).await.map_err(text)?;
            if all(db, of(org, &by)).await?.len() >= MOST {
                return Err(format!("You can connect at most {MOST} mailboxes."));
            }
            let conn = add_like(ext, records, org, args, &by, true).await?;
            let url = sign_in(ext, records, &conn, &by, false).await?;
            return Ok(json!({ "id": conn.id, "url": url }));
        }
        _ => {}
    }
    let d = one(db, org, &by, arg(args, "connection")).await?;
    match what {
        "connect" => {
            let conn = store::open(&ext.vault, &d)?;
            let url = sign_in(ext, records, &conn, &by, false).await?;
            Ok(json!({ "id": conn.id, "url": url }))
        }
        "usual" => {
            choose(db, org, &by, Some(id(&d))).await?;
            Ok(json!({ "usual": true }))
        }
        "test" => test(ext, records, &d).await,
        "disconnect" => {
            let conn = store::open(&ext.vault, &d)?;
            let done = disconnect(ext, records, (d, conn)).await?;
            choose(db, org, &by, None).await?;
            Ok(done)
        }
        _ => Err("Integrations does not know this request.".into()),
    }
}
