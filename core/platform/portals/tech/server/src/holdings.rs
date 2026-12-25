//! Where else a person is: which records of the other portals hold an email address, worked out from what those portals
//! tell of their records (`<portal>.<module>.created/updated/deleted/restored`). The index (`tech_holdings`) keeps no
//! address and no phone number, only a hash of it with the organization, and which portal, list and record it was seen in.
//!
//! It knows what was said since Tech began to listen, so the answer carries that day, and it can only point: no
//! portal lets another one erase its records. Whoever handles the request opens the record there.

use crate::clock::{format, parse};
use crate::codes::hidden;
use crate::monitors::whole;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const HOLDINGS: &str = "tech_holdings";
const VERBS: [&str; 4] = ["created", "updated", "deleted", "restored"];
/// Addresses kept of one record: a list of thousands in one text is not somebody's record.
const MOST: usize = 50;

/// What stays after a person is removed everywhere, said to whoever closes the request.
pub const STAYS: [&str; 4] = [
    "Backups, until they are replaced by newer ones.",
    "The history in the Logs portal of who changed what.",
    "Messages that were already sent to the person.",
    "Records from before Tech began to listen, and everything outside DashApp.",
];

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(HOLDINGS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let by = |keys| IndexModel::builder().keys(keys).build();
    db.collection::<Document>(HOLDINGS)
        .create_indexes([
            by(doc! { "orgId": 1, "who": 1 }),
            by(doc! { "orgId": 1, "record": 1 }),
        ])
        .await?;
    Ok(())
}

pub fn bindings() -> impl Iterator<Item = String> {
    VERBS.iter().map(|verb| format!("*.*.{verb}"))
}

/// The end of the names of fields that hold a phone number: `phone`, `customerPhone`, `mobile`.
const PHONES: [&str; 3] = ["phone", "mobile", "whatsapp"];

/// How a person is told from others here: a phone by its last ten digits, however it is typed, an address as it is.
fn mark(who: &str) -> String {
    let digits: String = who.chars().filter(char::is_ascii_digit).collect();
    if who.contains('@') || digits.len() < 7 {
        return who.to_owned();
    }
    format!("tel:{}", &digits[digits.len().saturating_sub(10)..])
}

/// Every phone number in the fields of a record that are named so.
fn phones(v: &Value, found: &mut BTreeSet<String>) {
    match v {
        Value::Array(all) => all.iter().for_each(|v| phones(v, found)),
        Value::Object(all) => {
            for (key, v) in all {
                let named = PHONES.iter().any(|p| key.to_lowercase().ends_with(p));
                let tel = v.as_str().map(mark).filter(|m| m.starts_with("tel:"));
                match tel.filter(|_| named) {
                    Some(tel) => {
                        found.insert(tel);
                    }
                    None => phones(v, found),
                }
            }
        }
        _ => {}
    }
}

/// Every address in a record's values, in small letters.
fn addresses(v: &Value, found: &mut BTreeSet<String>) {
    match v {
        Value::String(text) if text.contains('@') => {
            let cut = |c: char| c.is_whitespace() || "<>()[]{},;:\"'|/".contains(c);
            let words = text.split(cut).map(|w| w.trim_matches('.').to_lowercase());
            found.extend(words.filter(|w| is_email(w)));
        }
        Value::Array(all) => all.iter().for_each(|v| addresses(v, found)),
        Value::Object(all) => all.values().for_each(|v| addresses(v, found)),
        _ => {}
    }
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let mut parts = ev.kind.splitn(3, '.');
    let (Some(portal), Some(module), Some(verb)) = (parts.next(), parts.next(), parts.next())
    else {
        return Ok(());
    };
    // What Tech itself keeps is counted by `traces`, and a customer's wish to go is the request itself.
    let id = ev.data["id"].as_str().unwrap_or_default();
    if portal == "tech"
        || ev.kind.starts_with(crate::leaving::ASKED)
        || !VERBS.contains(&verb)
        || id.is_empty()
        || ev.org_id.is_empty()
    {
        return Ok(());
    }
    let org = &ev.org_id;
    let table = table(records);
    let began = doc! { "$setOnInsert": { "at": DateTime::now() } };
    let since = doc! { "_id": format!("since:{org}") };
    table.update_one(since, began).upsert(true).await?;
    let at = DateTime::from_millis(parse(&ev.occurred_at).unwrap_or_default());
    let record = format!("{portal}.{module}.{id}");
    let this = doc! { "orgId": org, "record": &record };
    let mut newer = this.clone();
    newer.insert("at", doc! { "$gt": at });
    if table.find_one(newer).await?.is_some() {
        return Ok(());
    }
    if verb == "deleted" {
        let gone = doc! { "$set": { "deleted": true, "at": at } };
        table.update_many(this, gone).await?;
        return Ok(());
    }
    let mut found = BTreeSet::new();
    addresses(&ev.data["values"], &mut found);
    phones(&ev.data["values"], &mut found);
    for who in found.iter().take(MOST) {
        seen(records, org, who, [portal, module, id], at).await?;
    }
    let mut before = this;
    before.insert("at", doc! { "$lt": at });
    table.delete_many(before).await?;
    Ok(())
}

/// Remembers that a record (its portal, list and id) holds a person.
async fn seen(
    records: &Records,
    org: &str,
    who: &str,
    [portal, module, id]: [&str; 3],
    at: DateTime,
) -> ApiResult<()> {
    let who = hidden(org, who);
    let record = format!("{portal}.{module}.{id}");
    let row = doc! { "orgId": org, "who": &who, "record": &record, "portal": portal, "module": module, "deleted": false, "at": at };
    let key = doc! { "_id": format!("{who}:{record}") };
    let set = doc! { "$set": row };
    table(records).update_one(key, set).upsert(true).await?;
    Ok(())
}

/// Remembers the record of a customer who asked in an app, also when nothing about it was said since Tech listens.
pub async fn customer(
    records: &Records,
    org: &str,
    phone: &str,
    id: &str,
    at: DateTime,
) -> ApiResult<()> {
    let key = format!("{}:customers.customers.{id}", hidden(org, &mark(phone)));
    if table(records)
        .find_one(doc! { "_id": key })
        .await?
        .is_some()
    {
        return Ok(());
    }
    seen(
        records,
        org,
        &mark(phone),
        ["customers", "customers", id],
        at,
    )
    .await
}

/// The lists of other portals with records of this address or phone, and since when Tech listens.
pub async fn of(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let table = table(records);
    let which = doc! { "orgId": org, "who": hidden(org, &mark(email)) };
    let rows: Vec<Document> = table.find(which).await?.try_collect().await?;
    let mut lists: BTreeMap<(String, String), (u64, u64)> = BTreeMap::new();
    for d in &rows {
        let word = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let n = lists.entry((word("portal"), word("module"))).or_default();
        if d.get_bool("deleted").unwrap_or_default() {
            n.1 += 1;
        } else {
            n.0 += 1;
        }
    }
    let book = records.definitions();
    let items: Vec<Value> = lists
        .into_iter()
        .map(|((portal, module), (count, deleted))| {
            let m = book.module(&portal, &module);
            let section = m.and_then(|m| m.section.as_deref());
            json!({
                "portal": book.portal(&portal).map_or(portal.as_str(), |p| p.name.as_str()),
                "list": m.map_or(module.as_str(), |m| m.name.as_str()), "count": count, "deleted": deleted,
                "url": section.map(|s| format!("{}/o/{org}/{s}", portal_url(&portal))),
            })
        })
        .collect();
    let began = table
        .find_one(doc! { "_id": format!("since:{org}") })
        .await?;
    let began = began.map(|d| format(whole(&d, "at")));
    Ok(json!({ "since": began, "items": items }))
}

/// What is left in the lists of [`of`], a line for each.
pub fn left(elsewhere: &Value) -> Vec<String> {
    let items = elsewhere["items"].as_array().into_iter().flatten();
    items
        .filter(|i| i["count"] != 0)
        .map(|i| {
            let word = |k: &str| i[k].as_str().unwrap_or_default().to_owned();
            format!("{}, {}: {}", word("portal"), word("list"), i["count"])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_found_wherever_they_stand() {
        let mut found = BTreeSet::new();
        let values = json!({ "to": ["Ana <Ana@Example.com>"], "note": "ask bob@x.test.", "n": 3, "deep": { "by": "c@x.test" }, "no": "a @ b" });
        addresses(&values, &mut found);
        let all: Vec<&str> = found.iter().map(String::as_str).collect();
        assert_eq!(all, ["ana@example.com", "bob@x.test", "c@x.test"]);
    }

    #[test]
    fn phones_are_found_in_their_fields_only() {
        let mut found = BTreeSet::new();
        let values = json!({ "customerPhone": "+91 98765-43210", "lines": [{ "phone": "098765 43210" }, { "mobile": "12" }], "number": "9000000001", "whatsapp": true, "note": "call 9000000002" });
        phones(&values, &mut found);
        let all: Vec<&str> = found.iter().map(String::as_str).collect();
        assert_eq!(all, ["tel:9876543210"]);
        assert_eq!(mark("ana1234567@x.test"), "ana1234567@x.test");
    }
}
