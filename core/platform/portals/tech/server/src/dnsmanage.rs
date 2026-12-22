//! Managing DNS, not only watching it: adding, changing and deleting the records of a domain at the real provider
//! through the organization's DNS connection in Integrations (Cloudflare, GoDaddy, DigitalOcean), and moving a domain's
//! records from one provider to Cloudflare. Tech holds no key. Every change is previewed first (Integrations answers a
//! dry run: what the record is now and what it will be), needs a confirmation and a reason, is written to
//! `tech_dns_changes` and to the domain's history, is published as `tech.dns-changes.created`, and lands in the
//! organization's list of records. The daily compare with the real DNS (`lookups.rs`) goes on as before.
//! A domain can only be managed by the organization that lists it, and when two list the same name, the first one does.

use crate::clock::{format, now_ms, parse, text};
use crate::connect;
use crate::desk::Answer;
use crate::domains::DOMAINS;
use crate::monitors::{self, whole};
use crate::routes::{field_error, manager, refuse};
use crate::trail;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, Outcome, Records};
use portal_engine::seal::token;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const CHANGES: &str = "tech_dns_changes";
const LIST: &str = "dns-records";
/// The kinds of record the connections write.
const TYPES: [&str; 6] = ["A", "AAAA", "CNAME", "MX", "TXT", "NS"];
/// Changes and moves, per organization.
const PER_MINUTE: Limit = Limit::per_minute(u32::MAX, 30);
const SHOWN: i64 = 100;
/// Records one move copies.
const MOST: usize = 200;

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(CHANGES)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let keys = doc! { "orgId": 1, "domainId": 1, "at": -1 };
    db.collection::<Document>(CHANGES)
        .create_index(IndexModel::builder().keys(keys).build())
        .await?;
    Ok(())
}

/// One domain of the organization, as the connection knows it.
#[derive(Debug, Clone)]
pub struct Zone {
    pub org: String,
    /// The id of its record in the list of domains.
    pub id: String,
    pub host: String,
    /// The provider writes whole names (`www.example.com`) rather than relative ones (`www`, `@`).
    pub whole: bool,
    /// Nameservers the provider says the domain has, when it says.
    pub nameservers: Vec<String>,
}

impl Zone {
    /// A name inside the domain without the domain: `@` for the domain itself.
    pub fn relative(&self, name: &str) -> String {
        let n = name.trim().to_lowercase().trim_end_matches('.').to_owned();
        if n == "@" || n == self.host {
            "@".to_owned()
        } else if let Some(front) = n.strip_suffix(&format!(".{}", self.host)) {
            front.to_owned()
        } else {
            n
        }
    }

    /// A name as the provider writes it.
    pub fn name(&self, name: &str) -> String {
        match (self.whole, self.relative(name).as_str()) {
            (false, r) => r.to_owned(),
            (true, "@") => self.host.clone(),
            (true, r) => format!("{r}.{}", self.host),
        }
    }
}

/// A domain name as people write it: lower case, labels of letters, digits and hyphens.
fn host_ok(d: &str) -> bool {
    d.len() <= 253
        && d.contains('.')
        && d.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

/// Whether a name may be written in the zone of `host`: a label or labels of letters, digits, `_`, `*` and `-`.
fn name_ok(name: &str) -> bool {
    let n = name.trim().trim_end_matches('.');
    !n.is_empty()
        && n.len() <= 253
        && n.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && l.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_*@".contains(c))
        })
}

/// The organization's own domain, checked: it is listed here, and no other organization listed it first.
async fn listed(records: &Records, org: &str, id: &str) -> ApiResult<(String, i64)> {
    let r = crate::routes::live_record(
        records,
        org,
        DOMAINS,
        id,
        "This domain is not on your list.",
    )
    .await?;
    let host = text(&r.values, "domain").unwrap_or_default().to_lowercase();
    let host = host.trim_start_matches("*.").to_owned();
    if !host_ok(&host) {
        return Err(field_error("domain", "Write the domain like example.com."));
    }
    let mine = parse(&r.created_at).unwrap_or_else(now_ms);
    let first = doc! { "orgId": { "$ne": org }, "deletedAt": Bson::Null, "values.domain": { "$in": [&host, format!("*.{host}")] },
    "createdAt": { "$lt": DateTime::from_millis(mine) } };
    if records.coll(DOMAINS).find_one(first).await?.is_some() {
        return Err(ApiError::forbidden(
            "Another organization listed this domain first, so only it can change its DNS.",
        ));
    }
    Ok((host, mine))
}

/// The zone of one of the organization's domains at a connection (the default one when `connection` is empty).
pub async fn zone(
    records: &Records,
    org: &str,
    id: &str,
    connection: &str,
    by: &str,
) -> ApiResult<Zone> {
    let (host, _) = listed(records, org, id).await?;
    let found = connect::ask(records, org, "dns.domains", connection, json!({}), by).await?;
    let all = found["domains"].as_array().cloned().unwrap_or_default();
    let Some(one) = all.iter().find(|d| {
        d["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(&host))
    }) else {
        return Err(refuse(format!(
            "The DNS connection does not reach {host}. Check the connection in Integrations."
        )));
    };
    Ok(Zone {
        org: org.to_owned(),
        id: id.to_owned(),
        host,
        // Cloudflare knows a domain by a zone id; the others by its name.
        whole: one["id"] != one["name"],
        nameservers: one["nameServers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_str().map(str::to_owned))
            .collect(),
    })
}

/// What the organization may manage and what the connection reaches: `{ connected, message, domains }`.
pub async fn overview(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    let mine = crate::routes::every(records, org, DOMAINS).await?;
    let asked = connect::ask(records, org, "dns.domains", "", json!({}), by).await;
    let reach: Vec<String> = match &asked {
        Ok(v) => v["domains"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d["name"].as_str().map(str::to_lowercase))
            .collect(),
        Err(_) => Vec::new(),
    };
    let mut items = Vec::new();
    for r in &mine {
        let host = text(&r.values, "domain").unwrap_or_default().to_lowercase();
        let host = host.trim_start_matches("*.").to_owned();
        let allowed = listed(records, org, &r.id).await.is_ok();
        items.push(json!({ "id": r.id, "domain": host, "reachable": reach.contains(&host), "allowed": allowed }));
    }
    let message = asked.err().map(|e| e.0);
    Ok(json!({ "connected": message.is_none(), "message": message, "domains": items }))
}

// ---- Records ----

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordIn {
    /// The provider's id of a record that is changed.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub content: String,
    #[serde(default)]
    pub ttl: Option<i64>,
    #[serde(default)]
    pub proxied: Option<bool>,
    #[serde(default)]
    pub priority: Option<i64>,
}

impl RecordIn {
    /// The record as the provider takes it, or the messages by field.
    fn checked(&self, zone: &Zone) -> ApiResult<Value> {
        let kind = self.kind.trim().to_uppercase();
        if !TYPES.contains(&kind.as_str()) {
            return Err(field_error(
                "type",
                format!("Choose one of: {}.", TYPES.join(", ")),
            ));
        }
        if !name_ok(&self.name) {
            return Err(field_error(
                "name",
                "Write a name such as @, www or api, inside this domain.",
            ));
        }
        let content = self.content.trim();
        if content.is_empty() || content.chars().count() > 2000 || content.contains(['\r', '\n']) {
            return Err(field_error(
                "content",
                "Write the value on one line, up to 2000 characters.",
            ));
        }
        if self
            .ttl
            .is_some_and(|t| t != 1 && !(30..=86_400).contains(&t))
        {
            return Err(field_error(
                "ttl",
                "Use 1 (automatic) or 30 to 86400 seconds.",
            ));
        }
        if self.priority.is_some_and(|p| !(0..=65_535).contains(&p)) {
            return Err(field_error(
                "priority",
                "Use a whole number from 0 to 65535.",
            ));
        }
        if kind == "MX" && self.priority.is_none() {
            return Err(field_error("priority", "A mail record needs a priority."));
        }
        let mut v = json!({ "type": kind, "name": zone.name(&self.name), "content": content, "ttl": self.ttl,
            "proxied": self.proxied, "priority": self.priority });
        if let Some(id) = self.id.as_deref().map(str::trim).filter(|i| !i.is_empty()) {
            v["id"] = json!(id);
        }
        Ok(v)
    }
}

/// What a person asks for: save a record (id: change it) or delete one.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    /// `save` or `delete`.
    pub action: String,
    #[serde(default)]
    pub record: Option<RecordIn>,
    /// The provider's id of the record to delete.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub connection: Option<String>,
}

fn reason_of(c: &Change) -> ApiResult<String> {
    let why = c.reason.as_deref().unwrap_or_default().trim();
    if !(3..=500).contains(&why.chars().count()) {
        return Err(field_error("reason", "Say why in 3 to 500 characters."));
    }
    Ok(why.to_owned())
}

/// The call for Integrations: its kind and arguments.
fn request(zone: &Zone, c: &Change, dry: bool) -> ApiResult<(&'static str, Value)> {
    match c.action.as_str() {
        "save" => {
            let record = c
                .record
                .as_ref()
                .ok_or_else(|| field_error("record", "Write the record."))?;
            let args =
                json!({ "domain": zone.host, "record": record.checked(zone)?, "dryRun": dry });
            Ok(("dns.save", args))
        }
        "delete" => {
            let id = c.id.as_deref().map(str::trim).filter(|i| !i.is_empty());
            let id = id.ok_or_else(|| field_error("id", "Choose the record to delete."))?;
            Ok((
                "dns.delete",
                json!({ "domain": zone.host, "id": id, "dryRun": dry }),
            ))
        }
        _ => Err(field_error("action", "Choose save or delete.")),
    }
}

/// What a change does beyond the record itself, said plainly.
fn warnings(action: &str, before: &Value, after: &Value) -> Vec<String> {
    let kind = |v: &Value| v["type"].as_str().unwrap_or_default().to_owned();
    let mut out = Vec::new();
    if action == "delete" {
        match kind(before).as_str() {
            "MX" => out.push("Email sent to this domain may stop arriving.".to_owned()),
            "NS" => out.push("People may no longer find the domain.".to_owned()),
            "A" | "AAAA" | "CNAME" => {
                out.push("The address stops opening for visitors.".to_owned())
            }
            _ => {}
        }
    } else if !before.is_null() && before["content"] != after["content"] {
        out.push(
            "Visitors and mail follow the new value as soon as the old one expires.".to_owned(),
        );
    }
    if kind(after) == "NS" || kind(before) == "NS" {
        out.push(
            "Name server records decide who answers for the domain: be sure of them.".to_owned(),
        );
    }
    out
}

/// What would change, without changing it.
pub async fn preview(
    records: &Records,
    org: &str,
    id: &str,
    c: &Change,
    by: &str,
) -> ApiResult<Value> {
    let connection = c.connection.as_deref().unwrap_or_default();
    let zone = zone(records, org, id, connection, by).await?;
    let (kind, args) = request(&zone, c, true)?;
    let said = connect::ask(records, org, kind, connection, args, by).await?;
    let (before, after) = (said["before"].clone(), said["after"].clone());
    let action = said["action"].as_str().unwrap_or(&c.action).to_owned();
    let warn = warnings(&c.action, &before, &after);
    Ok(
        json!({ "domain": zone.host, "action": action, "before": before, "after": after, "warnings": warn }),
    )
}

/// A short line about a change, for the domain's history.
fn describe(action: &str, before: &Value, after: &Value) -> String {
    let of = |v: &Value| {
        format!(
            "{} {} {}",
            v["type"].as_str().unwrap_or_default(),
            v["name"].as_str().unwrap_or_default(),
            v["content"].as_str().unwrap_or_default()
        )
    };
    match action {
        "delete" => format!("Deleted {}", of(before)),
        "create" => format!("Added {}", of(after)),
        _ => format!("Changed {} to {}", of(before), of(after)),
    }
}

struct Done<'a> {
    action: &'a str,
    before: &'a Value,
    after: &'a Value,
    why: &'a str,
    by: &'a str,
    via: &'a str,
    error: Option<&'a str>,
}

/// Writes a change down for good: the audit row, the domain's history, and the event for the other portals.
async fn note(records: &Records, zone: &Zone, d: &Done<'_>) -> ApiResult<()> {
    let bson = |v: &Value| mongodb::bson::to_bson(v).unwrap_or(Bson::Null);
    table(records)
        .insert_one(doc! {
            "_id": token(12), "orgId": &zone.org, "domainId": &zone.id, "domain": &zone.host, "action": d.action,
            "before": bson(d.before), "after": bson(d.after), "reason": d.why, "by": d.by, "via": d.via,
            "ok": d.error.is_none(), "error": d.error, "at": DateTime::now(),
        })
        .await?;
    let line = describe(d.action, d.before, d.after);
    let said = d
        .error
        .map_or(line.clone(), |e| format!("Could not do this: {line}. {e}"));
    trail::note(records, &zone.org, &format!("dns:{}", zone.id), &said, d.by).await?;
    let values = json!({ "domain": zone.host, "action": d.action, "before": d.before, "after": d.after, "ok": d.error.is_none(), "reason": d.why });
    monitors::publish(
        records,
        &zone.org,
        "dns-changes",
        &format!("{}: {line}", zone.host),
        values,
        d.by,
    )
    .await
}

/// The organization's list of records follows what was done at the provider.
async fn keep_list(
    records: &Records,
    zone: &Zone,
    action: &str,
    before: &Value,
    after: &Value,
    by: &str,
) -> ApiResult<()> {
    let (org, actor) = (&zone.org, Actor::person(by));
    let kind = |v: &Value| v["type"].as_str().unwrap_or_default().to_lowercase();
    let value = |v: &Value| {
        v["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase()
    };
    let mut at = Map::new();
    at.insert("domain".into(), json!(zone.id));
    let all = records.all(org, LIST, &at).await?;
    let same = |v: &Value| {
        all.iter().find(|r| {
            text(&r.values, "type").as_deref() == Some(kind(v).as_str())
                && text(&r.values, "name").is_some_and(|n| {
                    zone.relative(&n) == zone.relative(v["name"].as_str().unwrap_or_default())
                })
                && text(&r.values, "value").is_some_and(|c| c.trim().to_lowercase() == value(v))
        })
    };
    if action == "delete" {
        if let Some(r) = same(before) {
            records
                .set_deleted(org, LIST, &r.id, true, None, &actor)
                .await?;
        }
        return Ok(());
    }
    let mut v = Map::new();
    v.insert("domain".into(), json!(zone.id));
    v.insert("type".into(), json!(kind(after)));
    v.insert(
        "name".into(),
        json!(zone.relative(after["name"].as_str().unwrap_or_default())),
    );
    v.insert("value".into(), json!(after["content"]));
    v.insert(
        "ttl".into(),
        after["ttl"]
            .as_i64()
            .filter(|t| *t > 1)
            .map_or(Value::Null, |t| json!(t)),
    );
    v.insert("priority".into(), after["priority"].clone());
    v.insert("proxied".into(), json!(after["proxied"] == json!(true)));
    let found = if before.is_null() { None } else { same(before) };
    match (action, found) {
        ("update", Some(r)) => {
            let mut merged = r.values.clone();
            merged.extend(v);
            if let Outcome::Conflict(_) = records
                .update(org, LIST, &r.id, &merged, r.version, &actor)
                .await?
            {
                tracing::warn!(org, "a DNS list entry changed meanwhile");
            }
        }
        _ => {
            if same(after).is_none() {
                records.create(org, LIST, &v, None, &actor).await?;
            }
        }
    }
    Ok(())
}

/// Makes the change at the provider after the person confirmed: asks once more as a dry run (the record may be gone
/// by now), then does it, writes it down and brings the organization's list into line.
pub async fn apply(
    s: &AppState,
    org: &str,
    id: &str,
    c: &Change,
    by: &str,
    via: &str,
) -> ApiResult<Value> {
    let records = &s.records;
    if !c.confirm {
        return Err(field_error(
            "confirm",
            "Look at what changes and confirm it first.",
        ));
    }
    let why = reason_of(c)?;
    s.limiter.check("tech-dns-change", None, org, PER_MINUTE)?;
    let seen = preview(records, org, id, c, by).await?;
    let connection = c.connection.as_deref().unwrap_or_default();
    let zone = zone(records, org, id, connection, by).await?;
    let (kind, args) = request(&zone, c, false)?;
    let done = connect::ask(records, org, kind, connection, args, by).await;
    let (before, mut after) = (seen["before"].clone(), seen["after"].clone());
    let action = seen["action"].as_str().unwrap_or("update").to_owned();
    if let Ok(v) = &done
        && !v["record"].is_null()
    {
        after = v["record"].clone();
    }
    let error = done.as_ref().err().map(|e| e.0.clone());
    let d = Done {
        action: &action,
        before: &before,
        after: &after,
        why: &why,
        by,
        via,
        error: error.as_deref(),
    };
    note(records, &zone, &d).await?;
    if let Err(e) = done {
        return Err(e.into());
    }
    if let Err(e) = keep_list(records, &zone, &action, &before, &after, by).await {
        tracing::warn!(org, error = %e.message, "the DNS list could not follow a change");
    }
    Ok(
        json!({ "done": true, "domain": zone.host, "action": action, "before": before, "after": after }),
    )
}

/// The records the provider has, each with whether the organization's list has it too.
pub async fn provider_records(
    records: &Records,
    org: &str,
    id: &str,
    connection: &str,
    by: &str,
) -> ApiResult<Value> {
    let zone = zone(records, org, id, connection, by).await?;
    let said = connect::ask(
        records,
        org,
        "dns.records",
        connection,
        json!({ "domain": zone.host }),
        by,
    )
    .await;
    let said = said?;
    let mut at = Map::new();
    at.insert("domain".into(), json!(id));
    let list = records.all(org, LIST, &at).await?;
    let items: Vec<Value> = said["records"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let has = list.iter().any(|l| {
                text(&l.values, "type")
                    .is_some_and(|t| t.eq_ignore_ascii_case(r["type"].as_str().unwrap_or_default()))
                    && text(&l.values, "name").is_some_and(|n| {
                        zone.relative(&n) == zone.relative(r["name"].as_str().unwrap_or_default())
                    })
                    && text(&l.values, "value").is_some_and(|c| {
                        c.trim()
                            .eq_ignore_ascii_case(r["content"].as_str().unwrap_or_default().trim())
                    })
            });
            let mut one = r.clone();
            one["listed"] = json!(has);
            one["relative"] = json!(zone.relative(r["name"].as_str().unwrap_or_default()));
            one
        })
        .collect();
    Ok(json!({ "domain": zone.host, "records": items, "nameservers": zone.nameservers }))
}

/// The changes made to a domain, newest first.
pub async fn history(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    listed(records, org, id).await?;
    let rows: Vec<Document> = table(records)
        .find(doc! { "orgId": org, "domainId": id })
        .sort(doc! { "at": -1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    let word = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let items: Vec<Value> = rows
        .iter()
        .map(|d| {
            json!({ "id": word(d, "_id"), "action": word(d, "action"), "reason": word(d, "reason"), "by": word(d, "by"), "via": word(d, "via"),
                "ok": d.get_bool("ok").unwrap_or(false), "error": d.get_str("error").ok(), "at": format(whole(d, "at")),
                "before": d.get("before").and_then(|b| serde_json::to_value(b).ok()).unwrap_or(Value::Null),
                "after": d.get("after").and_then(|b| serde_json::to_value(b).ok()).unwrap_or(Value::Null) })
        })
        .collect();
    Ok(json!({ "items": items }))
}

// ---- Moving a domain's records to another provider ----

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DnsMove {
    /// The connection the records are read from.
    pub from: String,
    /// The connection they are written to, such as the Cloudflare one.
    pub to: String,
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

fn same_record(a: &Value, b: &Value, to: &Zone) -> bool {
    let low = |v: &Value, k: &str| {
        v[k].as_str()
            .unwrap_or_default()
            .trim()
            .trim_end_matches('.')
            .to_lowercase()
    };
    low(a, "type") == low(b, "type")
        && to.relative(&low(a, "name")) == to.relative(&low(b, "name"))
        && low(a, "content") == low(b, "content")
}

/// What copying the records would do, and what is left for the person: nothing is written.
pub async fn plan_move(
    records: &Records,
    org: &str,
    id: &str,
    m: &DnsMove,
    by: &str,
) -> ApiResult<Value> {
    let (from, to) = (m.from.trim(), m.to.trim());
    if from.is_empty() || to.is_empty() || from == to {
        return Err(field_error("to", "Choose two different connections."));
    }
    let old = zone(records, org, id, from, by).await?;
    let new = zone(records, org, id, to, by).await.map_err(|e| {
        if e.status.is_client_error() {
            refuse(format!(
                "Add {} to the new provider first, then try again. {}",
                old.host, e.message
            ))
        } else {
            e
        }
    })?;
    let there = connect::ask(
        records,
        org,
        "dns.records",
        from,
        json!({ "domain": old.host }),
        by,
    )
    .await?;
    let here = connect::ask(
        records,
        org,
        "dns.records",
        to,
        json!({ "domain": old.host }),
        by,
    )
    .await?;
    let present: Vec<Value> = here["records"].as_array().cloned().unwrap_or_default();
    let (mut copy, mut left) = (Vec::new(), Vec::new());
    for r in there["records"].as_array().into_iter().flatten() {
        let kind = r["type"].as_str().unwrap_or_default().to_uppercase();
        let name = r["name"].as_str().unwrap_or_default();
        let skip = if kind == "NS" {
            Some("Name server records stay with the new provider.")
        } else if present.iter().any(|p| same_record(p, r, &new)) {
            Some("The new provider has it already.")
        } else {
            None
        };
        if let Some(why) = skip {
            left.push(json!({ "type": kind, "name": new.relative(name), "content": r["content"], "why": why }));
            continue;
        }
        let proxied = (new.whole).then(|| r["proxied"] == json!(true));
        copy.push(json!({ "type": kind, "name": new.name(name), "relative": new.relative(name), "content": r["content"],
            "ttl": r["ttl"], "priority": r["priority"], "proxied": proxied }));
    }
    if copy.len() > MOST {
        return Err(refuse(format!(
            "{} has more than {MOST} records to copy. Copy them in parts at the provider.",
            old.host
        )));
    }
    let steps = vec![
        format!("Copy {} record{} to the new provider.", copy.len(), if copy.len() == 1 { "" } else { "s" }),
        "Check the copied records there.".to_owned(),
        format!("At the registrar of {}, change the nameservers to the ones the new provider shows for the domain.", old.host),
        "Wait for the change to spread (up to a day), then use the daily compare here to see the live answers.".to_owned(),
    ];
    Ok(
        json!({ "domain": old.host, "copy": copy, "left": left, "nameservers": new.nameservers, "steps": steps }),
    )
}

/// Copies the records one by one; each that fails is said, the others still go.
pub async fn do_move(
    s: &AppState,
    org: &str,
    id: &str,
    m: &DnsMove,
    by: &str,
    via: &str,
) -> ApiResult<Value> {
    let records = &s.records;
    if !m.confirm {
        return Err(field_error(
            "confirm",
            "Look at what is copied and confirm it first.",
        ));
    }
    let why = m.reason.as_deref().unwrap_or_default().trim().to_owned();
    if !(3..=500).contains(&why.chars().count()) {
        return Err(field_error("reason", "Say why in 3 to 500 characters."));
    }
    s.limiter.check("tech-dns-change", None, org, PER_MINUTE)?;
    let plan = plan_move(records, org, id, m, by).await?;
    let new = zone(records, org, id, m.to.trim(), by).await?;
    let (mut copied, mut failed) = (0, Vec::new());
    for r in plan["copy"].as_array().into_iter().flatten() {
        let record = json!({ "type": r["type"], "name": r["name"], "content": r["content"], "ttl": r["ttl"], "priority": r["priority"], "proxied": r["proxied"] });
        let args = json!({ "domain": new.host, "record": record, "dryRun": false });
        match connect::ask(records, org, "dns.save", m.to.trim(), args, by).await {
            Ok(_) => copied += 1,
            Err(e) => {
                failed.push(json!({ "type": r["type"], "name": r["relative"], "error": e.0 }))
            }
        }
    }
    let summary = json!({ "copied": copied, "failed": failed.len() });
    let error =
        (!failed.is_empty()).then(|| format!("{} record(s) were not copied.", failed.len()));
    let d = Done {
        action: "move",
        before: &Value::Null,
        after: &summary,
        why: &why,
        by,
        via,
        error: error.as_deref(),
    };
    note(records, &new, &d).await?;
    Ok(
        json!({ "domain": new.host, "copied": copied, "failed": failed, "nameservers": new.nameservers, "steps": plan["steps"] }),
    )
}

// ---- The routes ----

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/dns";
    Router::new()
        .route(&format!("{t}/manage"), get(show))
        .route(&format!("{t}/manage/{{id}}/records"), get(read))
        .route(&format!("{t}/manage/{{id}}/preview"), post(look))
        .route(&format!("{t}/manage/{{id}}/apply"), post(change))
        .route(&format!("{t}/manage/{{id}}/history"), get(past))
        .route(&format!("{t}/move/{{id}}/plan"), post(plan))
        .route(&format!("{t}/move/{{id}}/apply"), post(copy))
}

type One = Path<(String, String)>;

async fn show(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let user = manager(&s, &h, &org).await?;
    overview(&s.records, &org, &user.email).await.map(Json)
}

#[derive(Deserialize)]
struct Which {
    #[serde(default)]
    connection: String,
}

async fn read(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    axum::extract::Query(w): axum::extract::Query<Which>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    provider_records(&s.records, &org, &id, &w.connection, &user.email)
        .await
        .map(Json)
}

async fn look(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(c): Json<Change>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    preview(&s.records, &org, &id, &c, &user.email)
        .await
        .map(Json)
}

async fn change(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(c): Json<Change>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    apply(&s, &org, &id, &c, &user.email, "page")
        .await
        .map(Json)
}

async fn past(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    manager(&s, &h, &org).await?;
    history(&s.records, &org, &id).await.map(Json)
}

async fn plan(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(m): Json<DnsMove>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    plan_move(&s.records, &org, &id, &m, &user.email)
        .await
        .map(Json)
}

async fn copy(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(m): Json<DnsMove>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    do_move(&s, &org, &id, &m, &user.email, "page")
        .await
        .map(Json)
}
