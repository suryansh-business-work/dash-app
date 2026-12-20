//! The organization's WhatsApp connections for the people who work in Communications: how each number and its credit
//! stand, what became of messages, and templates sent to WhatsApp for approval or taken away. [`crate::asks`] brings
//! their requests; nothing that comes back holds a key.

use crate::oauth::value_str;
use crate::providers::Category;
use crate::store::{self, Conn, Status};
use crate::{Integrations, asks, calls, carrier, dispatch, health, reconcile, templates, whatsapp};
use crate::{template_new, template_new::New};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiError;
use portal_engine::records::Records;
use serde_json::{Value, json};

const FROM: &str = "communications";

pub fn arg(args: &Value, key: &str) -> String {
    value_str(&args[key]).trim().to_owned()
}

pub fn iso(d: &Document, key: &str) -> Value {
    let at = d.get_datetime(key).ok().copied();
    json!(at.and_then(|t: DateTime| t.try_to_rfc3339_string().ok()))
}

/// The connections that Communications may know of: shared with every portal, or with this one.
fn mine(org: &str) -> Document {
    let mut filter = asks::shared(org);
    filter.insert("slot", Category::Whatsapp.id());
    filter
}

/// The one a request names, also one that is not working: its diagnostics say why.
async fn named(records: &Records, org: &str, args: &Value) -> Result<Document, String> {
    let mut filter = mine(org);
    filter.insert("_id", arg(args, "connection"));
    store::coll(&records.db)
        .find_one(filter)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "This WhatsApp connection is no longer in Integrations.".to_owned())
}

fn balance(d: &Document) -> Value {
    d.get_document("balance").map_or(Value::Null, |b| {
        json!({ "amount": b.get_f64("amount").unwrap_or(0.0), "currency": b.get_str("currency").unwrap_or_default(),
            "low": b.get_bool("low").unwrap_or(false), "at": iso(b, "at") })
    })
}

/// One connection as Communications shows it.
fn account(ext: &Integrations, d: &Document) -> Result<Value, String> {
    let conn = store::open(&ext.vault, d)?;
    let id = conn.provider.id.as_str();
    let on = d.get_bool("active").unwrap_or(true);
    let works = on && d.get_str("status").unwrap_or_default() == Status::Connected.as_str();
    let problem = match (on, works) {
        (false, _) => "It is switched off in Integrations.",
        (_, true) => "",
        _ => d
            .get_str("statusMessage")
            .unwrap_or("It needs a look in Integrations."),
    };
    let empty = Document::new();
    let t = d.get_document("templates").unwrap_or(&empty);
    Ok(json!({
        "id": conn.id, "name": conn.name, "provider": conn.provider.name, "works": works, "problem": problem,
        "isDefault": d.get_bool("isDefault").unwrap_or(false), "balance": balance(d),
        "tells": { "number": whatsapp::has_number(id), "balance": carrier::has_balance(id), "status": reconcile::supported(id) },
        "templates": { "count": t.get_i64("count").ok(), "at": iso(t, "at"), "error": t.get_str("error").unwrap_or_default(),
            "reads": templates::readable(&conn).err().unwrap_or_default(), "writes": template_new::missing(&conn) },
    }))
}

/// Every WhatsApp connection, as it is known here: no provider is asked.
async fn accounts(ext: &Integrations, records: &Records, org: &str) -> Result<Value, String> {
    let all: Vec<Document> = store::coll(&records.db)
        .find(mine(org))
        .sort(doc! { "isDefault": -1, "createdAt": 1, "_id": 1 })
        .limit(50)
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let items: Vec<Value> = all.iter().filter_map(|d| account(ext, d).ok()).collect();
    Ok(json!({ "items": items }))
}

fn text(e: ApiError) -> String {
    e.message
}

type Opened = (Document, Conn);

async fn opened(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Opened, String> {
    let d = named(records, org, args).await?;
    let conn = store::open(&ext.vault, &d)?;
    Ok((d, conn))
}

/// How the number, the credit and everything around one connection stands, asked of the provider now.
async fn look(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let (_, conn) = opened(ext, records, org, args).await?;
    let id = conn.provider.id.as_str();
    let number = if whatsapp::has_number(id) {
        let read = whatsapp::look(ext, records, &conn).await;
        read.unwrap_or_else(|e| {
            let label = "The number could not be read";
            vec![health::line("number", "bad", label, e.message)]
        })
    } else {
        let label = format!("{} does not tell how the number stands", conn.provider.name);
        vec![health::line("number", "info", &label, "")]
    };
    let mut checks = Vec::new();
    if carrier::has_balance(id)
        && let Err(e) = carrier::keep_balance(ext, records, &conn).await
    {
        let label = "The credit could not be read";
        checks.push(health::line("credit", "warn", label, e.message));
    }
    // Read again: the credit was just kept.
    let d = named(records, org, args).await?;
    let all = health::diagnostics(ext, records, &d).await.map_err(text)?;
    // The credit has a place of its own.
    checks.extend(all.into_iter().filter(|l| l["id"] != "balance"));
    Ok(json!({ "account": account(ext, &d)?, "number": number, "checks": checks }))
}

async fn settle(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let (_, conn) = opened(ext, records, org, args).await?;
    if !reconcile::supported(&conn.provider.id) {
        return Err(format!(
            "{} cannot be asked: it only reports by itself.",
            conn.provider.name
        ));
    }
    let asked = reconcile::connection(ext, records, &conn, true).await;
    let (asked, news) = asked.map_err(text)?;
    Ok(json!({ "asked": asked, "news": news }))
}

async fn read_again(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let d = named(records, org, args).await?;
    let count = templates::sync(ext, records, &d).await.map_err(text)?;
    Ok(json!({ "count": count, "busy": count.is_none() }))
}

/// Writes or deletes a template, then reads the list again, so every portal hears of it.
async fn template(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
    write: bool,
) -> Result<Value, String> {
    let id = arg(args, "connection");
    let slot = Category::Whatsapp.id();
    let d = dispatch::pick_named(records, org, FROM, "Communications", slot, &id).await?;
    let conn = store::open(&ext.vault, &d)?;
    let why = template_new::missing(&conn);
    if !why.is_empty() {
        return Err(why);
    }
    let done = if write {
        let new = New::read(args)?;
        let made = template_new::create(&ext.ctx, &conn, &new);
        calls::logged(records, &conn, "new template", made).await?
    } else {
        let (name, at) = (arg(args, "name"), arg(args, "templateId"));
        let gone = template_new::delete(&ext.ctx, &conn, &name, &at);
        calls::logged(records, &conn, "delete template", gone).await?;
        json!({ "deleted": true })
    };
    // It is done, whatever comes of reading the list now: else the schedule reads it.
    if !matches!(templates::sync(ext, records, &d).await, Ok(Some(_))) {
        templates::due(records, &conn.id).await;
    }
    Ok(done)
}

pub async fn run(
    ext: &Integrations,
    records: &Records,
    org: &str,
    what: &str,
    args: &Value,
) -> Result<Value, String> {
    match what {
        "accounts" => accounts(ext, records, org).await,
        "look" => look(ext, records, org, args).await,
        "reconcile" => settle(ext, records, org, args).await,
        "read-templates" => read_again(ext, records, org, args).await,
        "create-template" => template(ext, records, org, args, true).await,
        "delete-template" => template(ext, records, org, args, false).await,
        _ => Err("Integrations does not know this request.".into()),
    }
}
