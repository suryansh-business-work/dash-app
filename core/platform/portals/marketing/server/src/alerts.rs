//! Alerts: what happened in the last week that somebody should know about, from the records the portal has anyway. Each
//! person has their own "seen until" and may switch kinds off; alerts that only owners and admins can act on are shown
//! to them alone.

use crate::common::{RUNS, Viewer, refuse, viewer};
use crate::social::chats::{Chat, Message};
use crate::social::cut;
use crate::store::{self, Row};
use crate::util::{DAY_MS, day_key, day_start, instant, now_ms, parse_instant, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// What each person has seen and switched off.
pub const READS: &str = "_alert_reads";
/// Days an alert stays.
const DAYS: i64 = 7;
/// Alerts of one kind that are shown.
const PER_KIND: usize = 40;
const MOST: i64 = 40;

/// The kinds, their names, and whether only owners and admins get them.
const KINDS: [(&str, &str, bool); 12] = [
    ("post-failed", "Posts that were not published", false),
    ("post-published", "Posts that were published", false),
    ("approval", "Waiting for your approval", true),
    ("account", "Social accounts with a problem", false),
    ("campaign-failed", "Campaigns that failed", false),
    ("inbox", "New in the social inbox", false),
    ("chat", "New direct messages", false),
    ("handover", "Chats AI left to people", false),
    ("post-removed", "Posts deleted at their network", false),
    ("web-lead", "New leads from the website", false),
    ("task", "Your tasks that are due", false),
    ("run-failed", "Automation runs that failed", true),
];

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/alerts", get(list_route).put(change_route))
}

struct Alert {
    kind: &'static str,
    id: String,
    title: String,
    detail: String,
    at: i64,
    /// The page to open: a section of the portal, with what it opens there.
    section: &'static str,
    query: String,
}

/// What an alert of a record says: when, its title and one line more.
type Say<'a> = &'a (dyn Fn(&RecordView) -> Option<(i64, String, String)> + Sync);

struct Feed<'a> {
    records: &'a Records,
    org: &'a str,
    since: i64,
    now: i64,
    out: Vec<Alert>,
}

impl Feed<'_> {
    fn push(&mut self, mut found: Vec<Alert>) {
        found.retain(|a| a.at >= self.since && a.at <= self.now);
        found.sort_by_key(|a| -a.at);
        found.truncate(PER_KIND);
        self.out.append(&mut found);
    }

    /// Alerts from the records of a module that have a value in a field.
    async fn module(
        &mut self,
        kind: &'static str,
        section: &'static str,
        filter: Option<(&str, &str)>,
        param: &str,
        say: Say<'_>,
    ) -> ApiResult<()> {
        let m: Map<String, Value> = filter
            .map(|(k, v)| (k.to_owned(), json!(v)))
            .into_iter()
            .collect();
        let rows = self.records.all(self.org, section, &m).await?;
        let found = rows.iter().filter_map(|r| {
            let (at, title, detail) = say(r)?;
            let query = if param.is_empty() {
                String::new()
            } else {
                format!("?{param}={}", r.id)
            };
            Some(Alert {
                kind,
                id: r.id.clone(),
                title,
                detail,
                at,
                section,
                query,
            })
        });
        self.push(found.collect());
        Ok(())
    }
}

fn changed(r: &RecordView) -> i64 {
    parse_instant(&r.updated_at).unwrap_or(0)
}

fn said(r: &RecordView, key: &str) -> String {
    let t = text(&r.values, key).unwrap_or_default();
    t.chars().take(200).collect()
}

fn time(r: &RecordView, key: &str) -> Option<i64> {
    parse_instant(&said(r, key))
}

/// Why a social account needs somebody, and since when.
fn trouble(r: &RecordView, now: i64) -> Option<(i64, String)> {
    let status = said(r, "status");
    if status == "reconnect" || status == "error" {
        let why = text(&r.values, "lastError");
        let why = why.unwrap_or_else(|| "Connect it again in the Integrations portal.".into());
        return Some((changed(r), why));
    }
    let ends = day_start(&said(r, "tokenExpires"), 0)?;
    let warn = ends - DAYS * DAY_MS;
    (warn <= now).then(|| {
        let day = day_key(ends, 0);
        (
            warn,
            format!("Its connection ends on {day}. Connect it again before."),
        )
    })
}

async fn feed(records: &Records, org: &str, who: &Viewer, off: &[String]) -> ApiResult<Vec<Alert>> {
    let now = now_ms();
    let mut f = Feed {
        records,
        org,
        since: now - DAYS * DAY_MS,
        now,
        out: Vec::new(),
    };
    for (kind, _, managers) in KINDS {
        if off.iter().any(|o| o == kind) || managers && !who.manager {
            continue;
        }
        match kind {
            "post-failed" => {
                let say = |r: &RecordView| Some((changed(r), said(r, "title"), said(r, "error")));
                let only = Some(("status", "failed"));
                f.module(kind, "posts", only, "post", &say).await?;
            }
            "post-published" => {
                let say = |r: &RecordView| {
                    let at = time(r, "publishedAt")?;
                    Some((at, said(r, "title"), said(r, "network")))
                };
                let only = Some(("status", "published"));
                f.module(kind, "posts", only, "post", &say).await?;
            }
            "post-removed" => {
                let say = |r: &RecordView| Some((changed(r), said(r, "title"), said(r, "network")));
                let only = Some(("status", "removed"));
                f.module(kind, "posts", only, "post", &say).await?;
            }
            "chat" => {
                // One alert a chat, as new as its last message, until somebody read or answered it.
                let waits = doc! { "data.unread": { "$gt": 0 }, "data.status": "open", "data.lastIn": { "$gte": f.since } };
                let chats = store::some::<Chat>(
                    records,
                    org,
                    waits,
                    doc! { "data.lastIn": -1, "_id": 1 },
                    0,
                    MOST,
                )
                .await?;
                let found = chats
                    .iter()
                    .map(|c| chat(kind, c, cut(&c.data.last_text, 200), c.data.last_in));
                f.push(found.collect());
            }
            "handover" => {
                let left = doc! { "data.decided": { "$regex": "^Left to people" }, "data.at": { "$gte": f.since } };
                let order = doc! { "data.at": -1, "_id": 1 };
                let left = store::some::<Message>(records, org, left, order, 0, MOST).await?;
                let ids: Vec<&str> = left.iter().map(|m| m.data.chat.as_str()).collect();
                let chats =
                    store::find::<Chat>(records, org, doc! { "_id": { "$in": ids } }).await?;
                // Only the newest of a chat, and only while nobody of the team answered.
                let mut told = std::collections::HashSet::new();
                let found = left.iter().filter_map(|m| {
                    let c = chats.iter().find(|c| c.id == m.data.chat)?;
                    let open = c.data.last_out < m.data.at && c.data.status == "open";
                    let why = m.data.decided.as_deref().unwrap_or_default();
                    (open && told.insert(c.id.clone()))
                        .then(|| chat(kind, c, cut(why, 200), m.data.at))
                });
                let found = found.collect();
                f.push(found);
            }
            "approval" => {
                let say = |r: &RecordView| {
                    let at = parse_instant(&r.created_at)?;
                    Some((at, said(r, "title"), said(r, "requestedBy")))
                };
                let only = Some(("status", "pending"));
                f.module(kind, "approvals", only, "", &say).await?;
            }
            "account" => {
                let say = |r: &RecordView| {
                    let (at, why) = trouble(r, now)?;
                    // A problem that lasts stays on the list until it is solved.
                    Some((at.max(now - DAYS * DAY_MS), said(r, "name"), why))
                };
                let only = Some(("type", "social"));
                f.module(kind, "channels", only, "", &say).await?;
            }
            "campaign-failed" => {
                let say = |r: &RecordView| Some((changed(r), said(r, "name"), said(r, "error")));
                let only = Some(("status", "failed"));
                f.module(kind, "campaigns", only, "campaign", &say).await?;
            }
            "inbox" => {
                let say = |r: &RecordView| {
                    let at = time(r, "receivedAt").or_else(|| parse_instant(&r.created_at))?;
                    Some((at, said(r, "author"), said(r, "message")))
                };
                let only = Some(("status", "open"));
                f.module(kind, "inbox", only, "", &say).await?;
            }
            "task" => {
                let say = |r: &RecordView| {
                    let mine = said(r, "assignee").eq_ignore_ascii_case(&who.email);
                    let due = day_start(&said(r, "dueDate"), 0).filter(|_| mine)?;
                    Some((due, said(r, "title"), format!("Due {}", said(r, "dueDate"))))
                };
                let only = Some(("status", "open"));
                f.module(kind, "tasks", only, "", &say).await?;
            }
            "web-lead" => {
                let leads = crate::website::new_leads(records, org, f.since).await?;
                let found = leads.into_iter().map(|l| Alert {
                    kind,
                    title: if l.data.name.is_empty() {
                        l.data.email
                    } else {
                        l.data.name
                    },
                    detail: l.data.campaign_name,
                    id: l.id,
                    at: l.updated,
                    section: "website",
                    query: "?selectedtab=leads".into(),
                });
                f.push(found.collect());
            }
            _ => {
                let failed = doc! { "orgId": org, "status": { "$ne": "completed" }, "finishedAt": { "$gte": f.since } };
                let runs: Vec<Document> = records
                    .db
                    .collection::<Document>(RUNS)
                    .find(failed)
                    .sort(doc! { "finishedAt": -1 })
                    .limit(i64::try_from(PER_KIND).unwrap_or(40))
                    .await?
                    .try_collect()
                    .await?;
                let found = runs.iter().map(|d| {
                    let steps = d.get_array("steps").map(Vec::as_slice).unwrap_or_default();
                    let wrong = steps
                        .iter()
                        .filter_map(|s| s.as_document())
                        .find(|s| s.get_bool("ok") == Ok(false));
                    Alert {
                        kind,
                        id: d
                            .get_object_id("_id")
                            .map(|i| i.to_hex())
                            .unwrap_or_default(),
                        title: d.get_str("name").unwrap_or_default().into(),
                        detail: wrong
                            .and_then(|s| s.get_str("detail").ok())
                            .unwrap_or_default()
                            .into(),
                        at: d.get_i64("finishedAt").unwrap_or(0),
                        section: "activity",
                        query: String::new(),
                    }
                });
                f.push(found.collect());
            }
        }
    }
    f.out.sort_by_key(|a| -a.at);
    Ok(f.out)
}

fn encoded(id: &str) -> String {
    url::form_urlencoded::byte_serialize(id.as_bytes()).collect()
}

/// The alert of a chat, which opens it.
fn chat(kind: &'static str, c: &Row<Chat>, detail: String, at: i64) -> Alert {
    Alert {
        kind,
        id: c.id.clone(),
        title: c.data.title(),
        detail,
        at,
        section: "chats",
        query: format!("?chat={}", encoded(&c.id)),
    }
}

struct Seen {
    at: i64,
    off: Vec<String>,
    /// Until when the bell keeps quiet.
    muted: i64,
    sound: bool,
}

impl Seen {
    /// Whether the person has not seen it. Moments are shown without their milliseconds.
    fn unseen(&self, a: &Alert) -> bool {
        a.at / 1000 > self.at / 1000
    }
}

fn key(org: &str, email: &str) -> String {
    format!("{org}:{}", email.to_lowercase())
}

async fn seen(records: &Records, org: &str, email: &str) -> ApiResult<Seen> {
    let d = records
        .db
        .collection::<Document>(READS)
        .find_one(doc! { "_id": key(org, email) })
        .await?
        .unwrap_or_default();
    let off = d.get_array("off").map(Vec::as_slice).unwrap_or_default();
    Ok(Seen {
        at: d.get_i64("seenAt").unwrap_or(0),
        muted: d.get_i64("mutedUntil").unwrap_or(0),
        sound: d.get_bool("sound").unwrap_or(false),
        off: off
            .iter()
            .filter_map(|k| k.as_str().map(str::to_owned))
            .collect(),
    })
}

/// The alerts of a person, the newest first, and what they switched off.
async fn list(records: &Records, org: &str, who: &Viewer) -> ApiResult<Value> {
    let s = seen(records, org, &who.email).await?;
    let alerts = feed(records, org, who, &s.off).await?;
    let items: Vec<Value> = alerts
        .iter()
        .map(|a| {
            json!({
                "id": format!("{}:{}", a.kind, a.id), "kind": a.kind, "title": a.title, "detail": a.detail, "at": instant(a.at),
                "section": a.section, "query": a.query, "new": s.unseen(a),
            })
        })
        .collect();
    let kinds: Vec<Value> = KINDS
        .iter()
        .filter(|(_, _, managers)| who.manager || !managers)
        .map(|(id, label, _)| {
            json!({ "id": id, "label": label, "on": !s.off.iter().any(|o| o == id) })
        })
        .collect();
    let new = alerts.iter().filter(|a| s.unseen(a)).count();
    let muted = Some(s.muted).filter(|m| *m > now_ms()).map(instant);
    Ok(json!({
        "items": items, "new": new, "kinds": kinds, "days": DAYS, "mutedUntil": muted, "sound": s.sound,
    }))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Change {
    /// The newest alert the person has seen; never moves backwards.
    seen_at: Option<String>,
    /// The kinds they do not want.
    off: Option<Vec<String>>,
    /// Hours the bell keeps quiet from now, 1 to 168; 0 ends it.
    mute_hours: Option<i64>,
    /// A sound for something new.
    sound: Option<bool>,
}

async fn change(records: &Records, org: &str, who: &Viewer, c: Change) -> ApiResult<Value> {
    let mut set = doc! { "orgId": org, "person": &who.email };
    let mut update = Document::new();
    if let Some(at) = &c.seen_at {
        let at = parse_instant(at).ok_or_else(|| refuse("Give the day and time."))?;
        update.insert("$max", doc! { "seenAt": at.min(now_ms()) });
    }
    if let Some(off) = c.off {
        if off.iter().any(|o| !KINDS.iter().any(|(k, _, _)| k == o)) {
            return Err(refuse("Pick kinds from the list."));
        }
        set.insert("off", off);
    }
    if let Some(hours) = c.mute_hours {
        if !(0..=168).contains(&hours) {
            return Err(refuse("Mute for 1 to 168 hours, or 0 to end it."));
        }
        set.insert("mutedUntil", now_ms() + hours * 3_600_000);
    }
    if let Some(on) = c.sound {
        set.insert("sound", on);
    }
    update.insert("$set", set);
    records
        .db
        .collection::<Document>(READS)
        .update_one(doc! { "_id": key(org, &who.email) }, update)
        .upsert(true)
        .await?;
    list(records, org, who).await
}

async fn list_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(list(&st.records, &org, &who).await?))
}

async fn change_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(c): Json<Change>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(change(&st.records, &org, &who, c).await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SeenArgs {
    /// Everything up to this moment counts as seen (ISO 8601).
    seen_until: String,
}

fn caller(c: &ToolCall) -> Viewer {
    Viewer {
        email: c.actor.email.clone(),
        manager: c.person.as_ref().is_none_or(|p| p.manages()),
    }
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_marketing_alerts",
            "What happened in marketing in the last 7 days that needs somebody: failed or deleted posts, failed campaigns, approvals, accounts with a problem, new messages and chats, chats AI left to people, website leads, due tasks.",
            |c: ToolCall, _: Nothing| async move {
                list(&c.state.records, &c.org, &caller(&c)).await
            },
        )
        .for_members(),
        McpTool::write(
            "mark_marketing_alerts_seen",
            "Marks your own marketing alerts as seen up to a moment.",
            |c: ToolCall, a: SeenArgs| async move {
                let seen = Change {
                    seen_at: Some(a.seen_until),
                    ..Change::default()
                };
                change(&c.state.records, &c.org, &caller(&c), seen).await
            },
        )
        .for_members(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, World, world};
    use axum::http::{Method, StatusCode as S};

    const PATH: &str = "/alerts";

    fn kinds(v: &Value) -> Vec<&str> {
        let items = v["items"].as_array().unwrap();
        items.iter().map(|a| a["kind"].as_str().unwrap()).collect()
    }

    async fn fill(w: &World) {
        let now = now_ms();
        let post = json!({ "title": "Launch", "network": "x", "status": "draft" });
        for (status, at) in [
            ("failed", now),
            ("published", now - DAY_MS),
            ("published", now - 9 * DAY_MS),
        ] {
            let mut p = post.clone();
            p["status"] = json!(status);
            p["error"] = json!("Too long");
            p["publishedAt"] = json!(instant(at));
            w.seed("posts", p).await;
        }
        let ask = json!({ "title": "Check this", "kind": "post", "status": "pending", "requestedBy": "sam@acme.com" });
        w.seed("approvals", ask).await;
        let soon = day_key(now + 3 * DAY_MS, 0);
        for c in [
            json!({ "name": "Shop", "type": "social", "network": "x", "status": "error", "lastError": "Signed out" }),
            json!({ "name": "Soon", "type": "social", "network": "x", "status": "connected", "tokenExpires": soon }),
            json!({ "name": "Fine", "type": "social", "network": "x", "status": "connected" }),
            json!({ "name": "Again", "type": "social", "network": "x", "status": "reconnect" }),
        ] {
            w.seed("channels", c).await;
        }
        let hello = json!({ "message": "Is it open?", "kind": "comment", "network": "x", "status": "open", "author": "Asha" });
        w.seed("inbox", hello).await;
        for who in ["sam@acme.com", "owner@acme.com"] {
            let task = json!({ "title": "Call", "kind": "todo", "status": "open", "assignee": who, "dueDate": day_key(now, 0) });
            w.seed("tasks", task).await;
        }
        let steps = [crate::common::RunStep {
            label: "a".into(),
            ok: false,
            detail: "No answer".into(),
        }];
        let db = &w.h.records.db;
        crate::common::log_run(
            db,
            ORG,
            "publishing",
            "Scheduled posts",
            "schedule",
            now,
            &steps,
        )
        .await;
    }

    #[tokio::test]
    async fn everybody_gets_their_own() {
        let w = world().await;
        fill(&w).await;
        let v = w.ok(&w.member, Method::GET, PATH, None).await;
        let got = kinds(&v);
        for (kind, n) in [
            ("post-failed", 1),
            ("post-published", 1),
            ("account", 3),
            ("inbox", 1),
            ("task", 1),
            ("approval", 0),
            ("run-failed", 0),
        ] {
            assert_eq!(got.iter().filter(|k| **k == kind).count(), n, "{kind}: {v}");
        }
        assert_eq!(v["new"], got.len());
        assert_eq!(v["kinds"].as_array().unwrap().len(), KINDS.len() - 2);
        let all = v["items"].as_array().unwrap();
        let failed = all.iter().find(|a| a["kind"] == "post-failed").unwrap();
        assert_eq!(
            (&failed["section"], &failed["detail"]),
            (&json!("posts"), &json!("Too long"))
        );
        assert!(failed["query"].as_str().unwrap().starts_with("?post="));
        let v = w.ok(&w.owner, Method::GET, PATH, None).await;
        assert!(kinds(&v).contains(&"approval") && kinds(&v).contains(&"run-failed"));

        // Seen never moves backwards, and belongs to one person.
        let until = json!({ "seenAt": instant(now_ms()) });
        let v = w.ok(&w.member, Method::PUT, PATH, Some(until)).await;
        assert_eq!(v["new"], 0);
        let back = json!({ "seenAt": "2020-01-01T00:00:00Z", "off": ["inbox", "task"] });
        let v = w.ok(&w.member, Method::PUT, PATH, Some(back)).await;
        assert_eq!(v["new"], 0);
        assert!(!kinds(&v).contains(&"inbox"));
        assert_ne!(w.ok(&w.owner, Method::GET, PATH, None).await["new"], 0);
        for bad in [json!({ "seenAt": "soon" }), json!({ "off": ["nope"] })] {
            w.refused(
                &w.member,
                Method::PUT,
                PATH,
                Some(bad),
                S::UNPROCESSABLE_ENTITY,
            )
            .await;
        }
        w.h.drop().await;
    }

    #[tokio::test]
    async fn chats_ring_until_somebody_answers_and_the_bell_can_rest() {
        let w = world().await;
        let now = now_ms();
        let records = &w.h.records;
        for (person, unread, last_out, status) in [
            ("p1", 1, 0, "open"),
            ("p2", 0, now, "open"),
            ("p3", 2, 0, "done"),
        ] {
            let c = Chat {
                connection: "ig".into(),
                name: "Asha".into(),
                last_text: "Are you open?".into(),
                last_in: now - 5000,
                last_out,
                unread,
                status: status.into(),
                ..Chat::default()
            };
            let id = format!("ig:{person}");
            store::once(records, ORG, &id, c, "x").await.unwrap();
            for n in 0..2 {
                let m = Message {
                    chat: store::key(ORG, &id),
                    at: now - 6000 + n,
                    decided: Some("Left to people: they ask for a price.".into()),
                    ..Message::default()
                };
                store::once(records, ORG, &format!("{person}{n}"), m, "x")
                    .await
                    .unwrap();
            }
        }
        let gone = json!({ "title": "Old offer", "network": "x", "status": "removed" });
        w.seed("posts", gone).await;
        let v = w.ok(&w.member, Method::GET, PATH, None).await;
        let count = |kind: &str| kinds(&v).iter().filter(|k| **k == kind).count();
        assert_eq!(
            (count("chat"), count("handover"), count("post-removed")),
            (1, 1, 1),
            "{v}"
        );
        let all = v["items"].as_array().unwrap();
        let chat = all.iter().find(|a| a["kind"] == "chat").unwrap();
        assert_eq!(
            (&chat["section"], &chat["query"], &chat["detail"]),
            (
                &json!("chats"),
                &json!("?chat=acme%3Aig%3Ap1"),
                &json!("Are you open?")
            )
        );
        assert_eq!(
            (&v["mutedUntil"], &v["sound"]),
            (&Value::Null, &json!(false))
        );
        let rest = json!({ "muteHours": 8, "sound": true });
        let v = w.ok(&w.member, Method::PUT, PATH, Some(rest)).await;
        assert!(v["mutedUntil"].is_string() && v["sound"] == true, "{v}");
        let end = Some(json!({ "muteHours": 0 }));
        let v = w.ok(&w.member, Method::PUT, PATH, end).await;
        assert!(v["mutedUntil"].is_null() && v["sound"] == true, "{v}");
        let long = Some(json!({ "muteHours": 169 }));
        let bad = S::UNPROCESSABLE_ENTITY;
        w.refused(&w.member, Method::PUT, PATH, long, bad).await;
        w.h.drop().await;
    }

    #[tokio::test]
    async fn over_mcp() {
        let w = world().await;
        fill(&w).await;
        let mut mcp = w.h.mcp().await;
        let v = mcp
            .call("list_marketing_alerts", json!({ "org": ORG }))
            .await;
        assert!(kinds(&v.unwrap()).contains(&"approval"));
        let args = json!({ "org": ORG, "reason": "read them", "seen_until": instant(now_ms()) });
        let v = mcp.call("mark_marketing_alerts_seen", args).await.unwrap();
        assert_eq!(v["new"], 0);
        w.h.drop().await;
    }
}
