//! Contacts without an email address, a phone number or a handle whose missing detail stands in another record of the
//! same person: a customer other portals tell of, a form on the website, a direct message, somebody who was found.
//! It is worked out anew each time, so it is never old. Nothing is filled in before somebody says yes; a detail that
//! was left out does not come back.

use crate::common::{every, fields, save, viewer};
use crate::found::Found;
use crate::social::chats::Chat;
use crate::store::{self, Kept, key};
use crate::util::{email_key, text};
use crate::website::results::Lead;
use crate::winback::{self, phone_key};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};

pub const LEFT: &str = "_missing_details_left";
const FIELDS: [&str; 3] = ["email", "phone", "handle"];
/// As many as one page shows and one answer takes.
const MOST: usize = 100;

/// A detail somebody did not want.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Left {
    contact: String,
    field: String,
}

impl Kept for Left {
    const COLL: &'static str = LEFT;
    const GONE: &'static str = "This detail is not on the list any more.";
}

/// What one record says of a person.
#[derive(Debug, Default, Clone)]
pub struct Said {
    pub contact: String,
    pub email: String,
    pub phone: String,
    pub handle: String,
    /// Where it stands.
    pub from: &'static str,
}

impl Said {
    fn get(&self, field: &str) -> &str {
        match field {
            "email" => &self.email,
            "phone" => &self.phone,
            _ => &self.handle,
        }
    }

    /// Everything the person is known by here.
    fn keys(&self) -> Vec<String> {
        let all = FIELDS.map(|f| (f, plain(f, self.get(f))));
        let mut out: Vec<String> = all
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(f, v)| format!("{f}:{v}"))
            .collect();
        if !self.contact.is_empty() {
            out.push(format!("contact:{}", self.contact));
        }
        out
    }
}

/// A detail as two records of one person share it, however they write it; empty when it is no address or number.
fn plain(field: &str, value: &str) -> String {
    match field {
        "email" => Some(email_key(value))
            .filter(|e| is_email(e))
            .unwrap_or_default(),
        "phone" => phone_key(value).unwrap_or_default(),
        _ => value.trim().trim_start_matches('@').to_lowercase(),
    }
}

/// Under what a left-out detail is remembered; the detail itself cannot be read from it.
fn about(contact: &str, field: &str, value: &str) -> String {
    let mark = Sha256::digest(plain(field, value).as_bytes());
    format!("{contact}:{field}:{}", hex::encode(&mark[..12]))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Missing {
    contact: String,
    name: String,
    field: &'static str,
    value: String,
    from: &'static str,
}

/// The missing details of these contacts that other records tell. A detail another contact has is left out: those two
/// may be different people.
fn work_out(contacts: &[Said], names: &HashMap<String, String>, others: &[Said]) -> Vec<Missing> {
    let taken: BTreeSet<String> = contacts
        .iter()
        .flat_map(|c| FIELDS.map(|f| format!("{f}:{}", plain(f, c.get(f)))))
        .collect();
    let mut by: HashMap<String, Vec<&Said>> = HashMap::new();
    for o in others {
        for k in o.keys() {
            by.entry(k).or_default().push(o);
        }
    }
    let mut out = Vec::new();
    for c in contacts {
        let same: Vec<&Said> = c
            .keys()
            .iter()
            .filter_map(|k| by.get(k))
            .flatten()
            .copied()
            .collect();
        for field in FIELDS.into_iter().filter(|f| c.get(f).is_empty()) {
            let mut seen = BTreeSet::new();
            for o in &same {
                let is = plain(field, o.get(field));
                if is.is_empty() || taken.contains(&format!("{field}:{is}")) || !seen.insert(is) {
                    continue;
                }
                out.push(Missing {
                    contact: c.contact.clone(),
                    name: names.get(&c.contact).cloned().unwrap_or_default(),
                    field,
                    value: o.get(field).trim().to_owned(),
                    from: o.from,
                });
            }
        }
    }
    out
}

async fn others(records: &Records, org: &str) -> ApiResult<Vec<Said>> {
    let mut out = winback::told(records, org).await?;
    for l in store::find::<Lead>(records, org, doc! {}).await? {
        out.push(Said {
            contact: l.data.contact,
            email: l.data.email,
            phone: l.data.phone,
            from: "website",
            ..Said::default()
        });
    }
    let known =
        doc! { "$or": [{ "data.contact": { "$ne": null } }, { "data.handle": { "$ne": "" } }] };
    for c in store::find::<Chat>(records, org, known).await? {
        let j = c.data.judged.unwrap_or_default();
        out.push(Said {
            contact: c.data.contact.unwrap_or_default(),
            email: j.email,
            phone: j.phone,
            handle: c.data.handle,
            from: "chat",
        });
    }
    for f in store::find::<Found>(records, org, doc! { "data.status": { "$ne": "left" } }).await? {
        out.push(Said {
            contact: f.data.contact,
            email: f.data.email,
            phone: f.data.phone,
            handle: f.data.handle,
            from: "found",
        });
    }
    Ok(out)
}

async fn all(records: &Records, org: &str) -> ApiResult<Vec<Missing>> {
    let contacts = every(records, org, "contacts").await?;
    let get = |v: &Map<String, Value>, k: &str| text(v, k).unwrap_or_default();
    let names = contacts
        .iter()
        .map(|c| (c.id.clone(), get(&c.values, "name")))
        .collect();
    let contacts: Vec<Said> = contacts
        .iter()
        .map(|c| Said {
            contact: c.id.clone(),
            email: get(&c.values, "email"),
            phone: get(&c.values, "phone"),
            handle: get(&c.values, "handle"),
            from: "",
        })
        .collect();
    let left = store::find::<Left>(records, org, doc! {}).await?;
    let left: BTreeSet<String> = left.into_iter().map(|l| l.id).collect();
    let mut out = work_out(&contacts, &names, &others(records, org).await?);
    out.retain(|m| !left.contains(&key(org, &about(&m.contact, m.field, &m.value))));
    Ok(out)
}

async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let all = all(records, org).await?;
    Ok(json!({ "total": all.len(), "items": &all[..all.len().min(MOST)] }))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct One {
    /// The contact's id, the field (email, phone or handle) and the value, as the list gives them.
    contact: String,
    field: String,
    value: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Decide {
    items: Vec<One>,
    /// take fills them in, leave keeps them off the list for good.
    action: String,
}

/// Fills in the details somebody said yes to, or leaves them out. Only what is on the list can be taken.
async fn decide(records: &Records, org: &str, d: &Decide, by: &str) -> ApiResult<Value> {
    let mut bad = Vec::new();
    if d.items.is_empty() || d.items.len() > MOST {
        bad.push(("items", "Pick 1 to 100 of them"));
    }
    if !["take", "leave"].contains(&d.action.as_str()) {
        bad.push(("action", "Pick take or leave"));
    }
    if !bad.is_empty() {
        return Err(fields(&bad));
    }
    let there = all(records, org).await?;
    let mut done = 0;
    let mut failed = Vec::new();
    let mut filled = BTreeSet::new();
    for i in &d.items {
        let on = there
            .iter()
            .find(|m| (&m.contact, m.field, &m.value) == (&i.contact, i.field.as_str(), &i.value));
        let Some(m) = on else {
            failed.push("One of them is not on the list any more.".to_owned());
            continue;
        };
        if d.action == "leave" {
            let left = Left {
                contact: m.contact.clone(),
                field: m.field.into(),
            };
            store::once(
                records,
                org,
                &about(&m.contact, m.field, &m.value),
                left,
                by,
            )
            .await?;
        } else if filled.insert((m.contact.clone(), m.field)) {
            let c = crate::common::live(records, org, "contacts", &m.contact).await?;
            let set = Map::from_iter([(m.field.to_owned(), json!(m.value))]);
            if let Err(e) = save(records, org, "contacts", &c, set, by).await {
                failed.push(format!("{}: {}", m.name, e.message));
                continue;
            }
        } else {
            failed.push(format!("{}: only one {} fits.", m.name, m.field));
            continue;
        }
        done += 1;
    }
    failed.dedup();
    Ok(json!({ "done": done, "failed": failed }))
}

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/missing-details", get(list_route))
        .route("/o/{org}/missing-details/decide", post(decide_route))
}

async fn list_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(list(&st.records, &org).await?))
}

async fn decide_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(d): Json<Decide>,
) -> Res {
    let by = viewer(&st, &h, &org).await?.email;
    decide(&st.records, &org, &d, &by).await.map(Json)
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_missing_details",
            "Email addresses, phone numbers and handles contacts lack and other records of the same person tell: customers, website forms, direct messages, found people.",
            |c: ToolCall, _: Nothing| async move { list(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "decide_missing_details",
            "Fills in missing details from list_missing_details (take) or keeps them off the list (leave).",
            |c: ToolCall, d: Decide| async move {
                decide(&c.state.records, &c.org, &d, &c.actor.email).await
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, world};
    use axum::http::{Method, StatusCode};

    #[test]
    fn a_detail_comes_from_the_same_person_only() {
        let said = |contact: &str, email: &str, phone: &str, handle: &str, from| Said {
            contact: contact.into(),
            email: email.into(),
            phone: phone.into(),
            handle: handle.into(),
            from,
        };
        let contacts = [
            said("a", "asha@example.com", "", "", ""),
            said("b", "", "+91 98765 43210", "@ben", ""),
            said("c", "cy@example.com", "", "cy", ""),
        ];
        let others = [
            said("", "Asha@Example.com", "98 7654 0000", "", "website"),
            said("", "asha@example.com", "9876540000", "", "customer"),
            said("", "ben@example.com", "", "BEN", "chat"),
            said("b", "not an address", "", "", "found"),
            // Cy has this address already.
            said("", "cy@example.com", "9876543210", "", "found"),
            said("", "dee@example.com", "", "dee", "chat"),
        ];
        let names = HashMap::from([("a".to_owned(), "Asha".to_owned())]);
        let found = work_out(&contacts, &names, &others);
        let brief: Vec<_> = found
            .iter()
            .map(|m| (m.contact.as_str(), m.field, m.value.as_str(), m.from))
            .collect();
        assert_eq!(
            brief,
            [
                ("a", "phone", "98 7654 0000", "website"),
                ("b", "email", "ben@example.com", "chat"),
            ]
        );
        assert_eq!(found[0].name, "Asha");
    }

    #[tokio::test]
    async fn details_are_taken_or_left_out() {
        let w = world().await;
        let asha = json!({ "name": "Asha", "email": "asha@example.com" });
        let asha = w.seed("contacts", asha).await;
        let ben = json!({ "name": "Ben", "phone": "+91 98765 43210" });
        let ben = w.seed("contacts", ben).await;
        for (id, email, phone) in [
            ("1", "asha@example.com", "+91 90000 00001"),
            ("2", "ben@example.com", "9876543210"),
            ("3", "ben@work.example", "9876543210"),
        ] {
            let v = json!({ "id": id, "values": { "name": id, "email": email, "phone": phone } });
            w.tells("customers.customers.created", 1, v).await;
        }
        let path = "/missing-details";
        let v = w.ok(&w.member, Method::GET, path, None).await;
        assert_eq!(v["total"], 3, "{v}");
        let of = |field: &str, contact: &str, value: &str| json!({ "contact": contact, "field": field, "value": value });
        let decide = format!("{path}/decide");
        for body in [
            json!({ "items": [], "action": "take" }),
            json!({ "items": [of("email", &ben, "x")], "action": "keep" }),
        ] {
            let bad = StatusCode::UNPROCESSABLE_ENTITY;
            w.refused(&w.member, Method::POST, &decide, Some(body), bad)
                .await;
        }
        let no = json!({ "items": [of("email", &ben, "ben@work.example")], "action": "leave" });
        let v = w.ok(&w.member, Method::POST, &decide, Some(no)).await;
        assert_eq!(v, json!({ "done": 1, "failed": [] }));
        let yes = json!({ "action": "take", "items": [
            of("phone", &asha, "+91 90000 00001"), of("email", &ben, "ben@example.com"), of("email", &ben, "mallory@example.com"),
        ] });
        let v = w.ok(&w.member, Method::POST, &decide, Some(yes)).await;
        assert_eq!(v["done"], 2);
        assert_eq!(v["failed"].as_array().unwrap().len(), 1);
        assert_eq!(w.values("contacts", &ben).await["email"], "ben@example.com");
        assert!(w.values("contacts", &asha).await["phone"].is_string());
        let v = w.ok(&w.member, Method::GET, path, None).await;
        assert_eq!(v["total"], 0, "{v}");
        let other = w.eve().await;
        let (s, _) = w.call(&other, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let coll = w.h.records.db.collection::<mongodb::bson::Document>(LEFT);
        let kept = coll.find_one(doc! { "orgId": ORG }).await.unwrap().unwrap();
        assert!(!kept.to_string().contains("work.example"));
        w.h.drop().await;
    }
}
