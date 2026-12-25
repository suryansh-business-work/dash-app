//! Leads who are also people the organization already knows: its team, members and customers. The CRM cannot read
//! another portal's records, so it keeps its own copy of what those portals tell by events (name, email, phone, where
//! it was told), and matches a lead's email addresses and phone numbers against it when somebody looks. Nothing is
//! written to the lead. A person can say that a lead is the same person although nothing matches, or that a match is
//! wrong; both are kept as links.

use super::{service, social::vs};
use crate::rules::{email_key, identity_keys, phone_key};
use crate::store;
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// One document per person told by another portal.
pub const PEOPLE: &str = "crm_people";
/// What a person said about a lead and a known person: they are the same (`same`), or they are not.
pub const LINKS: &str = "crm_people_links";
/// The portals and lists that tell of people, and what kind of person each one holds. Only what these events carry
/// is known: a portal that does not tell of its people is not matched.
pub const SOURCES: [(&str, &str, &str); 5] = [
    ("admin", "member-profiles", "team"),
    ("admin", "membership-subscribers", "member"),
    ("ecomm", "customers", "customer"),
    ("laundry", "customers", "customer"),
    ("customers", "customers", "customer"),
];
/// The phones on which customers are signed in to an app of the organization.
const SIGN_INS: &str = "customers.sign-ins.";
/// The most people one search answers.
const MOST: i64 = 30;
/// Keys asked of the database at once.
const CHUNK: usize = 500;
/// The most links one organization keeps.
const MOST_LINKS: i64 = 5000;

/// The routing keys the CRM listens to for people.
pub fn events() -> Vec<String> {
    SOURCES
        .iter()
        .map(|(portal, module, _)| format!("{portal}.{module}.*"))
        .chain([format!("{SIGN_INS}*")])
        .collect()
}

/// What a kind of person is called on the screens.
pub fn label(kind: &str) -> &'static str {
    match kind {
        "team" => "Team member",
        "member" => "Member",
        _ => "Customer",
    }
}

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    for keys in [doc! { "org": 1, "email": 1 }, doc! { "org": 1, "tail": 1 }] {
        store::coll(db, PEOPLE)
            .create_index(IndexModel::builder().keys(keys).build())
            .await?;
    }
    store::coll(db, LINKS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "lead": 1 })
                .build(),
        )
        .await?;
    Ok(())
}

fn clip(s: String, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Keeps on which phones a customer is signed in, and with the newest of them when they were last active.
async fn signed_in(records: &Records, ev: &Envelope, action: &str) -> Result<(), String> {
    let v = &ev.data["values"];
    let of = |k: &str| v[k].as_str().unwrap_or_default();
    let (Some(id), customer) = (ev.data["id"].as_str(), of("customer")) else {
        return Ok(());
    };
    if customer.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Ok(());
    }
    let at = format!("devices.{id}");
    let change = if action == "deleted" || of("status") == "ended" {
        doc! { "$unset": { at: "" } }
    } else {
        let one = doc! { "app": clip(of("app").into(), 60), "device": clip(of("device").into(), 60), "until": of("until") };
        doc! { "$set": { at: one }, "$max": { "seen": ev.occurred_at.as_str() } }
    };
    let person = doc! { "_id": format!("{}:customers.customers:{customer}", ev.org_id) };
    let done = store::coll(&records.db, PEOPLE)
        .update_one(person, change)
        .await;
    done.map(|_| ()).map_err(|e| e.to_string())
}

/// Keeps the CRM's copy of a person up to date. Other events are ignored.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if let Some(action) = ev.kind.strip_prefix(SIGN_INS)
        && ev.source == "customers"
    {
        return signed_in(records, ev, action).await;
    }
    let Some((portal, module, kind, action)) = SOURCES.iter().find_map(|(p, m, k)| {
        let rest = ev.kind.strip_prefix(&format!("{p}.{m}."))?;
        (ev.source == *p).then_some((*p, *m, *k, rest))
    }) else {
        return Ok(());
    };
    let Some(id) = ev.data["id"].as_str().filter(|i| !i.is_empty()) else {
        return Ok(());
    };
    let org = ev.org_id.as_str();
    let coll = store::coll(&records.db, PEOPLE);
    let key = doc! { "_id": format!("{org}:{portal}.{module}:{id}") };
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let email = email_key(&vs(v, "email"));
    let phone = [vs(v, "phone"), vs(v, "whatsapp")]
        .into_iter()
        .find(|p| phone_key(p).is_some());
    let done = if action == "deleted" || (email.is_none() && phone.is_none()) {
        coll.delete_one(key).await.map(|_| ())
    } else {
        let tail = phone.as_deref().and_then(phone_key).unwrap_or_default();
        let set = doc! {
            "org": org, "portal": portal, "module": module, "ref": id, "kind": kind,
            "name": clip(vs(v, "name"), 120), "email": email.unwrap_or_default(),
            "phone": clip(phone.unwrap_or_default(), 40), "tail": tail, "at": DateTime::now(),
        };
        let seen = vs(v, "lastSeen");
        coll.update_one(key, doc! { "$set": set, "$max": { "seen": seen } })
            .upsert(true)
            .await
            .map(|_| ())
    };
    done.map_err(|e| e.to_string())
}

/// A known person.
#[derive(Debug, Clone)]
struct Person {
    key: String,
    kind: String,
    portal: String,
    module: String,
    name: String,
    email: String,
    phone: String,
    /// When another portal last saw them; empty when none tells.
    seen: String,
    /// The phones they are signed in on: `{ app, device }`.
    devices: Vec<Value>,
}

/// The sign-ins that did not run out, by app and device, each pair once.
fn devices(d: &Document) -> Vec<Value> {
    let now = DateTime::now();
    let live = |one: &Document| {
        let until = one.get_str("until").unwrap_or_default();
        DateTime::parse_rfc3339_str(until).is_ok_and(|t| t > now)
    };
    let all = d
        .get_document("devices")
        .into_iter()
        .flat_map(Document::values);
    let mut out: Vec<Value> = Vec::new();
    for one in all.filter_map(|v| v.as_document()).filter(|one| live(one)) {
        let of = |k: &str| one.get_str(k).unwrap_or_default();
        let shown = json!({ "app": of("app"), "device": of("device") });
        if !out.contains(&shown) {
            out.push(shown);
        }
    }
    out
}

impl Person {
    fn of(d: &Document) -> Self {
        let text = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let portal = text("portal");
        let module = text("module");
        Self {
            key: format!("{portal}.{module}:{}", text("ref")),
            kind: text("kind"),
            portal,
            module,
            name: text("name"),
            email: text("email"),
            phone: text("phone"),
            seen: text("seen"),
            devices: devices(d),
        }
    }

    fn shown(&self, via: &str, by_hand: bool) -> Value {
        json!({
            "key": self.key, "kind": self.kind, "label": label(&self.kind), "portal": self.portal, "module": self.module,
            "name": self.name, "email": self.email, "phone": self.phone, "via": via, "byHand": by_hand,
            "lastSeen": self.seen, "devices": self.devices,
        })
    }
}

/// What the CRM knows about the leads asked for: the people their emails and phones match, and what was said by hand.
pub struct Index {
    by_email: HashMap<String, Vec<Person>>,
    by_tail: HashMap<String, Vec<Person>>,
    /// lead → person key → same (true) or not the same (false).
    said: HashMap<String, HashMap<String, bool>>,
    /// The people said to be the same, by key.
    linked: HashMap<String, Person>,
}

/// One lead's matches: those that count, and the automatic ones somebody said are wrong.
pub struct Matches {
    pub found: Vec<Value>,
    pub rejected: Vec<Value>,
}

impl Index {
    /// Reads who matches any of these identity keys (`rules::identity_keys`) in one organization.
    pub async fn load(records: &Records, org: &str, keys: &[(String, String)]) -> ApiResult<Self> {
        let coll = store::coll(&records.db, PEOPLE);
        let mut index = Self {
            by_email: HashMap::new(),
            by_tail: HashMap::new(),
            said: HashMap::new(),
            linked: HashMap::new(),
        };
        // An organization that was told of nobody has nothing to match.
        if coll.find_one(doc! { "org": org }).await?.is_none() {
            return Ok(index);
        }
        let pick = |kind: &str| -> Vec<&str> {
            let all: HashSet<&str> = keys
                .iter()
                .filter(|(k, _)| k == kind)
                .map(|(_, v)| v.as_str())
                .collect();
            all.into_iter().collect()
        };
        let emails = pick("email");
        let tails = pick("phone");
        let mut found: Vec<Document> = Vec::new();
        for (field, values) in [("email", &emails), ("tail", &tails)] {
            for chunk in values.chunks(CHUNK) {
                let by = doc! { "org": org, field: { "$in": chunk.to_vec() } };
                found.extend(coll.find(by).await?.try_collect::<Vec<_>>().await?);
            }
        }
        for d in &found {
            let p = Person::of(d);
            let email = d.get_str("email").unwrap_or_default().to_owned();
            let tail = d.get_str("tail").unwrap_or_default().to_owned();
            let list = |m: &mut HashMap<String, Vec<Person>>, k: String| {
                let at = m.entry(k).or_default();
                if !at.iter().any(|x| x.key == p.key) {
                    at.push(p.clone());
                }
            };
            if !email.is_empty() {
                list(&mut index.by_email, email);
            }
            if !tail.is_empty() {
                list(&mut index.by_tail, tail);
            }
        }
        let links: Vec<Document> = store::coll(&records.db, LINKS)
            .find(doc! { "org": org })
            .limit(MOST_LINKS)
            .await?
            .try_collect()
            .await?;
        let mut hand: Vec<String> = Vec::new();
        for l in &links {
            let (lead, person) = (
                l.get_str("lead").unwrap_or_default(),
                l.get_str("person").unwrap_or_default(),
            );
            let same = l.get_bool("same").unwrap_or(false);
            index
                .said
                .entry(lead.to_owned())
                .or_default()
                .insert(person.to_owned(), same);
            if same {
                hand.push(format!("{org}:{person}"));
            }
        }
        if !hand.is_empty() {
            let by = doc! { "_id": { "$in": hand } };
            for d in coll.find(by).await?.try_collect::<Vec<Document>>().await? {
                let p = Person::of(&d);
                index.linked.insert(p.key.clone(), p);
            }
        }
        Ok(index)
    }

    /// The people whose email or phone is one of these keys, with which of the two it was.
    fn automatic(&self, keys: &[(String, String)]) -> Vec<(&'static str, &Person)> {
        let mut out = Vec::new();
        for (kind, map) in [("email", &self.by_email), ("phone", &self.by_tail)] {
            for (k, v) in keys {
                if let Some(list) = map.get(v).filter(|_| k == kind) {
                    out.extend(list.iter().map(|p| (kind, p)));
                }
            }
        }
        out
    }

    /// Does an email or a phone of these keys say the lead is this person?
    pub fn matches(&self, keys: &[(String, String)], person: &str) -> bool {
        self.automatic(keys).iter().any(|(_, p)| p.key == person)
    }

    /// The people one lead (with these identity keys) is the same as, the ones said by hand first, then by email,
    /// then by phone; and the matches somebody turned down.
    pub fn of(&self, lead: &str, keys: &[(String, String)]) -> Matches {
        let said = self.said.get(lead);
        let mut found: Vec<Value> = Vec::new();
        let mut rejected: Vec<Value> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut by_hand: Vec<&Person> = said
            .into_iter()
            .flatten()
            .filter(|(_, same)| **same)
            .filter_map(|(key, _)| self.linked.get(key))
            .collect();
        by_hand.sort_by(|a, b| a.key.cmp(&b.key));
        let automatic = self.automatic(keys);
        for p in by_hand {
            seen.insert(p.key.clone());
            let via = automatic.iter().find(|(_, a)| a.key == p.key);
            found.push(p.shown(via.map_or("hand", |(k, _)| *k), true));
        }
        for (kind, p) in automatic {
            if !seen.insert(p.key.clone()) {
                continue;
            }
            if said.and_then(|s| s.get(&p.key)) == Some(&false) {
                rejected.push(p.shown(kind, false));
            } else {
                found.push(p.shown(kind, false));
            }
        }
        Matches { found, rejected }
    }
}

/// What the leads table shows beside a lead: the first person it is the same as, and how many there are.
pub fn summary(found: &[Value]) -> Option<Value> {
    let first = found.first()?;
    let seen = found.iter().filter_map(|p| p["lastSeen"].as_str()).max();
    let devices: Vec<&Value> = found
        .iter()
        .flat_map(|p| p["devices"].as_array().into_iter().flatten())
        .collect();
    Some(json!({
        "kind": first["kind"], "label": first["label"], "count": found.len(), "lastSeen": seen.unwrap_or_default(),
        "devices": devices,
    }))
}

/// The people a lead is the same as, and the matches somebody turned down.
pub async fn of_lead(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let lead = service::lead(records, org, id).await?;
    let keys = identity_keys(&lead.values);
    let index = Index::load(records, org, &keys).await?;
    let m = index.of(&lead.id, &keys);
    Ok(json!({ "items": m.found, "rejected": m.rejected }))
}

/// What a team member is called; their address when Admin told no name.
pub async fn team_name(records: &Records, org: &str, email: &str) -> ApiResult<String> {
    let found = store::coll(&records.db, PEOPLE)
        .find_one(doc! { "org": org, "kind": "team", "email": email.to_lowercase() })
        .await?;
    let name = found.map(|d| Person::of(&d).name).filter(|n| !n.is_empty());
    Ok(name.unwrap_or_else(|| email.to_owned()))
}

/// People the CRM knows, by a part of their name, email address or phone number.
pub async fn search(records: &Records, org: &str, q: &str, limit: Option<i64>) -> ApiResult<Value> {
    let q = q.trim();
    if q.chars().count() < 2 {
        return Err(ApiError::bad_request(
            "Type at least two letters of a name, an email address or a phone number.",
        ));
    }
    let like = doc! { "$regex": regex::escape(q), "$options": "i" };
    let digits: String = q.chars().filter(char::is_ascii_digit).collect();
    let mut any = vec![
        doc! { "name": like.clone() },
        doc! { "email": like.clone() },
    ];
    if digits.len() >= 4 {
        any.push(doc! { "tail": { "$regex": regex::escape(&digits) } });
    }
    let found: Vec<Document> = store::coll(&records.db, PEOPLE)
        .find(doc! { "org": org, "$or": any })
        .sort(doc! { "name": 1, "_id": 1 })
        .limit(limit.unwrap_or(MOST).clamp(1, MOST))
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = found
        .iter()
        .map(|d| Person::of(d).shown("", false))
        .collect();
    Ok(json!({ "items": items }))
}

/// A person key is `portal.module:id` of one of the sources.
fn valid_key(key: &str) -> bool {
    Regex::new(r"^[a-z]+\.[a-z-]+:[^\s:]{1,100}$").is_ok_and(|r| r.is_match(key))
}

/// Says a lead is the same person as a known one (`same`), or that it is not. Saying "not" about a person nothing
/// matched takes back what was said by hand. Answers the lead's people.
pub async fn set_same(
    records: &Records,
    org: &str,
    lead: &str,
    person: &str,
    same: bool,
    by: &str,
) -> ApiResult<Value> {
    let lead_record = service::lead(records, org, lead).await?;
    let person = person.trim();
    let known = valid_key(person)
        && store::coll(&records.db, PEOPLE)
            .find_one(doc! { "_id": format!("{org}:{person}") })
            .await?
            .is_some();
    if !known {
        return Err(ApiError::not_found(
            "That person is not known to the CRM. Search again.",
        ));
    }
    let keys = identity_keys(&lead_record.values);
    let index = Index::load(records, org, &keys).await?;
    let automatic = index.matches(&keys, person);
    let links = store::coll(&records.db, LINKS);
    let which = doc! { "_id": format!("{org}:{lead}:{person}") };
    if same || automatic {
        let set = doc! { "org": org, "lead": lead, "person": person, "same": same, "by": by, "at": DateTime::now() };
        links
            .update_one(which, doc! { "$set": set })
            .upsert(true)
            .await?;
    } else {
        links.delete_one(which).await?;
    }
    of_lead(records, org, lead).await
}

/// A lead that is gone takes what was said about it along.
pub async fn forget(records: &Records, org: &str, lead: &str) -> ApiResult<()> {
    store::coll(&records.db, LINKS)
        .delete_many(doc! { "org": org, "lead": lead })
        .await?;
    Ok(())
}
