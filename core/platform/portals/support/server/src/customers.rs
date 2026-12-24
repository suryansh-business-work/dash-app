//! One customer's history: every ticket, callback, chat, problem report and question that carries their email or phone
//! number, newest first. There is no customer record here, so the address and the number are what makes them one
//! person; a phone number matches on its last digits, however it was typed.

use crate::routes::{person, refuse};
use crate::rules::{self, number, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::{Bson, Document, Regex, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::is_email;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Records read per kind.
const MOST: i64 = 100;

struct Kind {
    module: &'static str,
    /// The field with the reference, and the prefix when an old record has none.
    no: (&'static str, &'static str),
    /// What the record is about, first one that has text.
    title: &'static [&'static str],
    name: &'static str,
    phone: bool,
}

const KINDS: [Kind; 5] = [
    Kind {
        module: "tickets",
        no: ("ticketNo", "ST"),
        title: &["subject"],
        name: "customer",
        phone: true,
    },
    Kind {
        module: "callbacks",
        no: ("requestNo", "CB"),
        title: &["reason"],
        name: "name",
        phone: true,
    },
    Kind {
        module: "chats",
        no: ("chatNo", "CH"),
        title: &["lastMessage"],
        name: "visitor",
        phone: true,
    },
    Kind {
        module: "problems",
        no: ("reportNo", "RPT"),
        title: &["message"],
        name: "reporter",
        phone: true,
    },
    Kind {
        module: "faq-submissions",
        no: ("", ""),
        title: &["question"],
        name: "",
        phone: false,
    },
];

/// The last ten digits of a number (all of a shorter one), with anything allowed between them; None under six digits.
pub fn phone_pattern(phone: &str) -> Option<String> {
    let digits: Vec<char> = phone.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 6 {
        return None;
    }
    let tail: Vec<String> = digits[digits.len().saturating_sub(10)..]
        .iter()
        .map(char::to_string)
        .collect();
    Some(format!("{}\\D*$", tail.join("\\D*")))
}

fn whose(kind: &Kind, email: &str, phone: Option<&str>) -> Option<Document> {
    let mut or = Vec::new();
    if !email.is_empty() {
        let same = Regex {
            pattern: format!("^{}$", regex::escape(email)),
            options: "i".into(),
        };
        or.push(doc! { "values.email": same });
    }
    if let Some(p) = phone.filter(|_| kind.phone) {
        or.push(doc! { "values.phone": Regex { pattern: p.to_owned(), options: String::new() } });
    }
    (!or.is_empty()).then(|| doc! { "$or": or })
}

async fn of_kind(
    records: &Records,
    org: &str,
    kind: &Kind,
    who: Document,
) -> ApiResult<Vec<RecordView>> {
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null };
    filter.extend(who);
    let mut cursor = records
        .coll(kind.module)
        .find(filter)
        .sort(doc! { "createdAt": -1, "_id": -1 })
        .limit(MOST)
        .await?;
    let mut rows = Vec::new();
    while cursor.advance().await? {
        rows.push(RecordView::from_doc(&cursor.deserialize_current()?));
    }
    Ok(rows)
}

/// The history of whoever has `email` or `phone`, with what they bought in the shop.
pub async fn history(records: &Records, org: &str, email: &str, phone: &str) -> ApiResult<Value> {
    let email = email.trim();
    let pattern = phone_pattern(phone);
    if email.is_empty() && pattern.is_none() {
        return Err(refuse("Enter an email address or a phone number."));
    }
    if !email.is_empty() && !is_email(email) {
        return Err(refuse("Enter a valid email address."));
    }
    let mut items: Vec<Value> = Vec::new();
    let mut counts = serde_json::Map::new();
    let (mut name, mut mail, mut tel) = (None, None, None);
    let mut open = 0;
    let mut ratings: Vec<f64> = Vec::new();
    for kind in &KINDS {
        let rows = match whose(kind, email, pattern.as_deref()) {
            Some(who) => of_kind(records, org, kind, who).await?,
            None => Vec::new(),
        };
        counts.insert(kind.module.into(), json!(rows.len()));
        for r in rows {
            let v = &r.values;
            name = name.or_else(|| text(v, kind.name));
            mail = mail.or_else(|| text(v, "email"));
            tel = tel.or_else(|| text(v, "phone"));
            let status = text(v, "status").unwrap_or_default();
            if kind.module == "tickets" {
                if !rules::is_done(&status) {
                    open += 1;
                }
                ratings.extend(number(v, "rating"));
            }
            let no = if kind.no.0.is_empty() {
                None
            } else {
                text(v, kind.no.0).or_else(|| Some(rules::ticket_no(kind.no.1, &r.id)))
            };
            let title = kind
                .title
                .iter()
                .find_map(|k| text(v, k))
                .unwrap_or_default();
            items.push(json!({
                "module": kind.module, "id": r.id, "no": no, "status": status, "at": r.created_at,
                "title": rules::preview_of(&title),
            }));
        }
    }
    items.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
    #[allow(clippy::cast_precision_loss)]
    let rating = (!ratings.is_empty())
        .then(|| (ratings.iter().sum::<f64>() / ratings.len() as f64 * 10.0).round() / 10.0);
    Ok(json!({
        "name": name,
        "email": mail.or_else(|| (!email.is_empty()).then(|| email.to_owned())),
        "phone": tel.or_else(|| (!phone.trim().is_empty()).then(|| phone.trim().to_owned())),
        "firstSeen": items.last().map(|i| i["at"].clone()),
        "lastSeen": items.first().map(|i| i["at"].clone()),
        "openTickets": open,
        "rating": rating,
        "counts": counts,
        "orders": crate::orders::of(records, org, email, phone).await?,
        "items": items,
    }))
}

/// People the picker shows.
const PEOPLE: usize = 10;

#[derive(Default)]
struct Known {
    name: Option<String>,
    email: Option<String>,
    phone: Option<String>,
    last: String,
    records: usize,
}

impl Known {
    fn is(&self, email: Option<&str>, tail: Option<&str>) -> bool {
        let mine = self.email.as_deref().map(str::to_lowercase);
        if let (Some(a), Some(b)) = (mine.as_deref(), email) {
            return a == b;
        }
        let digits = self.phone.as_deref().and_then(phone_pattern);
        tail.is_some() && digits.as_deref() == tail
    }
}

/// People who wrote or called before and whose name, email or phone number has `q`, latest first. One address is one
/// person; without an address, one phone number is.
pub async fn find(records: &Records, org: &str, q: &str) -> ApiResult<Value> {
    let q = q.trim();
    if q.chars().count() < 2 {
        return Ok(json!({ "items": [] }));
    }
    if q.chars().count() > 100 {
        return Err(refuse("Use at most 100 characters."));
    }
    let like = |pattern: String| Regex {
        pattern,
        options: "i".into(),
    };
    let words = like(regex::escape(q));
    // "98000 12" also finds "+91-98000-12345".
    let digits: Vec<String> = q
        .chars()
        .filter(char::is_ascii_digit)
        .map(String::from)
        .collect();
    let number = (digits.len() >= 3 && q.chars().all(|c| !c.is_alphabetic()))
        .then(|| like(digits.join("\\D*")));
    let mut rows: Vec<(String, Known)> = Vec::new();
    for kind in KINDS.iter().filter(|k| k.phone) {
        let mut or = vec![
            doc! { format!("values.{}", kind.name): &words },
            doc! { "values.email": &words },
        ];
        or.extend(number.iter().map(|n| doc! { "values.phone": n }));
        for r in of_kind(records, org, kind, doc! { "$or": or }).await? {
            let v = &r.values;
            let email = text(v, "email").filter(|e| is_email(e));
            let phone = text(v, "phone");
            if email.is_none() && phone.is_none() {
                continue;
            }
            let who = Known {
                name: text(v, kind.name),
                email,
                phone,
                ..Known::default()
            };
            rows.push((r.created_at.clone(), who));
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    let mut people: Vec<Known> = Vec::new();
    for (at, who) in rows {
        let email = who.email.as_deref().map(str::to_lowercase);
        let tail = who.phone.as_deref().and_then(phone_pattern);
        let same = people
            .iter_mut()
            .find(|p| p.is(email.as_deref(), tail.as_deref()));
        match same {
            Some(p) => {
                p.name = p.name.take().or(who.name);
                p.email = p.email.take().or(who.email);
                p.phone = p.phone.take().or(who.phone);
                p.records += 1;
            }
            None => people.push(Known {
                last: at,
                records: 1,
                ..who
            }),
        }
    }
    let items: Vec<Value> = people
        .iter()
        .take(PEOPLE)
        .map(|p| {
            json!({ "name": p.name, "email": p.email, "phone": p.phone, "lastSeen": p.last, "records": p.records })
        })
        .collect();
    Ok(json!({ "items": items }))
}

async fn find_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let q = q.get("q").map_or("", String::as_str);
    Ok(Json(find(&state.records, &org, q).await?))
}

async fn history_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let get = |k: &str| q.get(k).map_or("", String::as_str);
    Ok(Json(
        history(&state.records, &org, get("email"), get("phone")).await?,
    ))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/support/customer", get(history_route))
        .route("/o/{org}/support/customers", get(find_route))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_matches_however_it_was_typed() {
        let p = regex::Regex::new(&phone_pattern("+91 98000-12345").unwrap()).unwrap();
        for same in ["+919800012345", "98000 12345", "(0)98000-12345 "] {
            assert!(p.is_match(same), "{same}");
        }
        assert!(!p.is_match("+919800012346"));
        assert!(phone_pattern("12345").is_none());
        assert!(phone_pattern("").is_none());
    }
}
