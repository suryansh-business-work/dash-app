//! What stands behind every campaign email: the organization's own kinds of mail (Newsletter, Events), each of which
//! people can leave on its own, and the legal lines under every email, which nobody who writes one can take out.

use crate::api_public::escape;
use crate::common::{fields, keep_settings, manager, settings, viewer};
use crate::util::{email_key, now_ms};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

/// Who left which kind: one document per kind and email address.
pub const LEFT: &str = "_mail_kinds_left";
/// What a kind's name starts with where the fixed categories of mail stand.
pub const PREFIX: &str = "kind:";
/// Why somebody gets no campaign of a kind.
pub const OUT: &str = "Left this kind of email";
const KIND: &str = "mail-rules";
const MOST: usize = 12;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct MailKind {
    /// Stays the same when the name changes; empty for a new one.
    pub key: String,
    /// What people read, like Newsletter.
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Legal {
    /// The name of the company as it is registered.
    pub company: String,
    /// The postal address.
    pub address: String,
    /// How to reach it: an email address or a phone number.
    pub contact: String,
    /// https:// addresses of the privacy notice and the website.
    pub privacy: String,
    pub website: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct MailRules {
    pub kinds: Vec<MailKind>,
    pub legal: Legal,
}

impl MailRules {
    pub fn label(&self, key: &str) -> Option<&str> {
        let known = self.kinds.iter().find(|k| k.key == key);
        known.map(|k| k.label.as_str())
    }

    fn tidy(mut self) -> Self {
        let mut taken: Vec<String> = self.kinds.iter().map(|k| k.key.trim().to_owned()).collect();
        for (i, k) in self.kinds.iter_mut().enumerate() {
            k.label = k.label.trim().to_owned();
            if taken[i].is_empty() {
                let words = k.label.to_lowercase();
                let words = words.split(|c: char| !c.is_ascii_alphanumeric());
                let base = words
                    .filter(|w| !w.is_empty())
                    .collect::<Vec<_>>()
                    .join("-");
                let base = if base.is_empty() { "kind" } else { &base };
                let mut key: String = base.chars().take(40).collect();
                while taken.contains(&key) {
                    key.push('x');
                }
                taken[i] = key;
            }
            k.key.clone_from(&taken[i]);
        }
        let l = &mut self.legal;
        for part in [
            &mut l.company,
            &mut l.address,
            &mut l.contact,
            &mut l.privacy,
            &mut l.website,
        ] {
            *part = part.trim().to_owned();
        }
        self
    }

    /// What is wrong, by field of the form.
    fn problems(&self) -> Vec<(String, &'static str)> {
        let mut out = Vec::new();
        if self.kinds.len() > MOST {
            out.push(("kinds".to_owned(), "Keep at most 12 kinds"));
        }
        for (i, k) in self.kinds.iter().enumerate() {
            let at = format!("kinds.{i}.label");
            let same = |o: &MailKind| o.label.eq_ignore_ascii_case(&k.label) || o.key == k.key;
            let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            if k.label.is_empty() || k.label.chars().count() > 40 {
                out.push((at, "Give it a name of up to 40 characters"));
            } else if !k.key.chars().all(good) || k.key.len() > 60 {
                out.push((at, "This kind is not known. Add it again"));
            } else if self.kinds[..i].iter().any(same) {
                out.push((at, "Two kinds have this name"));
            }
        }
        let l = &self.legal;
        for (at, value) in [
            ("legal.company", &l.company),
            ("legal.address", &l.address),
            ("legal.contact", &l.contact),
        ] {
            if value.chars().count() > 300 {
                out.push((at.to_owned(), "Keep it under 300 characters"));
            }
        }
        for (at, value) in [("legal.privacy", &l.privacy), ("legal.website", &l.website)] {
            let web = value.starts_with("https://") && !value.contains(char::is_whitespace);
            if !value.is_empty() && (!web || value.len() > 500) {
                out.push((at.to_owned(), "Use an address that starts with https://"));
            }
        }
        out
    }
}

/// The lines as HTML; nothing when none are set.
pub fn lines(l: &Legal) -> String {
    let link = |url: &str, words: &str| {
        let is = !url.is_empty();
        is.then(|| format!("<a href=\"{}\">{words}</a>", escape(url)))
    };
    let said = |s: &str| (!s.is_empty()).then(|| escape(s).replace('\n', ", "));
    let parts = [
        said(&l.company),
        said(&l.address),
        said(&l.contact),
        link(&l.privacy, "Privacy"),
        link(&l.website, "Website"),
    ];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    if parts.is_empty() {
        return String::new();
    }
    let parts = parts.join(" &middot; ");
    format!("<p style=\"font-size:12px;color:#6b7280\">{parts}</p>")
}

pub async fn load(records: &Records, org: &str) -> ApiResult<MailRules> {
    settings(records, org, KIND).await
}

async fn keep(records: &Records, org: &str, r: MailRules, by: &str) -> ApiResult<Value> {
    let r = r.tidy();
    let problems = r.problems();
    if !problems.is_empty() {
        let problems: Vec<_> = problems.iter().map(|(k, m)| (k.as_str(), *m)).collect();
        return Err(fields(&problems));
    }
    keep_settings(records, org, KIND, &r, by).await?;
    Ok(json!(r))
}

// ---- Who left a kind ----

/// The email addresses that left a kind.
pub async fn left(records: &Records, org: &str, kind: &str) -> ApiResult<HashSet<String>> {
    if kind.is_empty() {
        return Ok(HashSet::new());
    }
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(LEFT)
        .find(doc! { "orgId": org, "kind": kind })
        .await?
        .try_collect()
        .await?;
    let email = |d: &Document| d.get_str("email").ok().map(str::to_owned);
    Ok(docs.iter().filter_map(email).collect())
}

fn id(org: &str, kind: &str, email: &str) -> String {
    format!("{org}:{kind}:{}", email_key(email))
}

/// Did this address leave the kind?
pub async fn has_left(records: &Records, org: &str, kind: &str, email: &str) -> ApiResult<bool> {
    if kind.is_empty() {
        return Ok(false);
    }
    let coll = records.db.collection::<Document>(LEFT);
    let found = coll.find_one(doc! { "_id": id(org, kind, email) }).await?;
    Ok(found.is_some())
}

/// Leaves a kind or comes back; true when that changed something.
pub async fn set(
    records: &Records,
    org: &str,
    kind: &str,
    email: &str,
    gets: bool,
) -> ApiResult<bool> {
    let coll = records.db.collection::<Document>(LEFT);
    let is = doc! { "_id": id(org, kind, email) };
    if gets {
        return Ok(coll.delete_one(is).await?.deleted_count > 0);
    }
    let set = doc! { "orgId": org, "kind": kind, "email": email_key(email), "at": now_ms() };
    let done = coll
        .update_one(is, doc! { "$setOnInsert": set })
        .upsert(true)
        .await?;
    Ok(done.upserted_id.is_some())
}

// ---- Routes and tools ----

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/mail-rules", get(show_route).put(keep_route))
}

async fn show_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<MailRules>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(load(&st.records, &org).await?))
}

async fn keep_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(r): Json<MailRules>,
) -> ApiResult<Json<Value>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(keep(&st.records, &org, r, &who.email).await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_email_kinds_and_footer",
            "The organization's own kinds of campaign email, which people can leave one by one, and the legal lines under every email.",
            |c: ToolCall, _: Nothing| async move { Ok(json!(load(&c.state.records, &c.org).await?)) },
        ),
        McpTool::write(
            "update_email_kinds_and_footer",
            "Replaces the kinds of campaign email (at most 12; keep the key of one that stays) and the legal lines. Read them first.",
            |c: ToolCall, r: MailRules| async move {
                keep(&c.state.records, &c.org, r, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, world};
    use axum::http::{Method, StatusCode};

    const PATH: &str = "/mail-rules";

    #[tokio::test]
    async fn people_leave_one_kind_and_the_legal_lines_stay() {
        let w = world().await;
        let bad = StatusCode::UNPROCESSABLE_ENTITY;
        let rules = json!({ "kinds": [{ "label": "Newsletter" }, { "label": " Events " }, { "label": "अ" }],
            "legal": { "company": "Acme <Ltd>", "address": "1 Road\nPune", "privacy": "https://acme.example/p?a=1&b=2" } });
        let member = w.refused(
            &w.member,
            Method::PUT,
            PATH,
            Some(rules.clone()),
            StatusCode::FORBIDDEN,
        );
        member.await;
        let kept = w.ok(&w.owner, Method::PUT, PATH, Some(rules)).await;
        assert_eq!(
            (&kept["kinds"][1]["key"], &kept["kinds"][2]["key"]),
            (&json!("events"), &json!("kind"))
        );
        assert_eq!(w.ok(&w.member, Method::GET, PATH, None).await, kept);
        let wrong = json!({ "kinds": [{ "label": "" }, { "label": "A" }, { "label": "a" }, { "key": "X y", "label": "B" }],
            "legal": { "company": "x".repeat(301), "website": "http://acme.example" } });
        let (s, v) = w.call(&w.owner, Method::PUT, PATH, Some(wrong)).await;
        assert_eq!(s, bad);
        for f in [
            "kinds.0.label",
            "kinds.2.label",
            "kinds.3.label",
            "legal.company",
            "legal.website",
        ] {
            assert!(v["fields"][f].is_string(), "{f}: {v}");
        }
        let many: Vec<Value> = (0..13)
            .map(|n| json!({ "label": format!("K{n}") }))
            .collect();
        let many = Some(json!({ "kinds": many }));
        w.refused(&w.owner, Method::PUT, PATH, many, bad).await;

        // A campaign of the kind: the email names the company, and its link knows the kind.
        let (list, _) = w.audience().await;
        let c = w.email(&list).await;
        let people = format!("/campaigns/{c}/people");
        let unknown = Some(json!({ "kind": "nope" }));
        w.refused(&w.member, Method::PUT, &people, unknown, bad)
            .await;
        let hand = Some(json!({ "kind": "newsletter" }));
        w.ok(&w.member, Method::PUT, &people, hand).await;
        let all = w.ok(&w.member, Method::GET, &people, None).await;
        assert_eq!(
            (&all["reached"], &all["hand"]["kind"]),
            (&json!(2), &json!("newsletter"))
        );
        let shown = w
            .ok(
                &w.member,
                Method::GET,
                &format!("/campaigns/{c}/preview"),
                None,
            )
            .await;
        let body = shown["body"].as_str().unwrap();
        assert!(
            body.contains("Acme &lt;Ltd&gt; &middot; 1 Road, Pune &middot; <a href=\"https://acme.example/p?a=1&amp;b=2\">Privacy</a>"),
            "{body}"
        );
        let link = body.split("href=\"").find(|p| p.contains("/unsubscribe?"));
        let link = link
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .replace("&amp;", "&");
        assert!(link.ends_with("&k=newsletter"), "{link}");
        let at = link.find("/api/").unwrap();
        let page = async |more: &str| w.public(&format!("{}{more}", &link[at..]), &[]).await.2;
        let first = page("").await;
        let (news, all) = (first.find("Stop Newsletter"), first.find("Stop marketing"));
        assert!(
            news.unwrap() < all.unwrap() && first.contains("Stop Events"),
            "{first}"
        );
        assert!(page("&c=kind:nope").await.contains("not valid"));
        let done = page("&c=kind:newsletter&confirm=1").await;
        assert!(done.contains("will not get Newsletter from us"), "{done}");
        page("&c=kind:newsletter&confirm=1").await;
        let all = w.ok(&w.member, Method::GET, &people, None).await;
        assert_eq!(all["reached"], 1);
        assert!(all["reasons"].to_string().contains(OUT), "{all}");
        let log = w
            .ok(&w.member, Method::GET, "/preferences/summary", None)
            .await;
        assert_eq!(
            (&log["optOuts"], &log["byCategory"][0]["label"]),
            (&json!(1), &json!("Newsletter"))
        );
        assert!(
            has_left(&w.h.records, ORG, "newsletter", "ASHA@example.com")
                .await
                .unwrap()
                != has_left(&w.h.records, ORG, "newsletter", "ben@example.com")
                    .await
                    .unwrap()
        );
        page("&c=kind:newsletter&confirm=1&back=1").await;
        let all = w.ok(&w.member, Method::GET, &people, None).await;
        assert_eq!(all["reached"], 2);

        let mut mcp = w.h.mcp().await;
        let read = mcp
            .call("get_email_kinds_and_footer", json!({ "org": ORG }))
            .await
            .unwrap();
        assert_eq!(read, kept);
        let none =
            json!({ "org": ORG, "reason": "clean", "confirm": true, "kinds": [], "legal": {} });
        let none = mcp.call("update_email_kinds_and_footer", none).await;
        assert_eq!(none.unwrap()["kinds"], json!([]));
        assert_eq!(lines(&Legal::default()), "");
        w.h.drop().await;
    }
}
