//! The note taker of every organization, as dashapp runs it (the Note Taker itself is the AI portal's). The platform
//! team sets a switch, a switch and a name per portal, the most an organization may use, and how full the server may
//! get. Tech tells the AI portal (`tech.notetaker.snapshot`) when that changes, when a portal starts and asks, and when
//! the server gets too full or has room again: then no new meeting is joined, and the running ones go on. The AI portal
//! says how the note taker is doing (`ai.notetaker-health.snapshot`).

use crate::clock::{format, now_ms};
use crate::routes::platform;
use crate::server::{Full, Machine};
use crate::settings::{SERVER_PLACE, merged};
use crate::{store, trail};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Extension, Json, Router};
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::catalog::catalog;
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value, json};
use std::time::Duration;

pub const SECTION: &str = "note-taker";
pub const HEARD: &str = "ai.notetaker-health.snapshot";
const TOLD: &str = "tech.notetaker.snapshot";
pub const EVERY: Duration = Duration::from_secs(60);
const KEPT: &str = "tech_note_taker";
/// The portals whose meetings it joins.
const PORTALS: [&str; 5] = ["ai", "bookings", "crm", "employee", "tech"];
const LANGUAGES: [&str; 5] = ["", "auto", "mixed", "hi", "en"];
/// Once paused, the server must be this many points under the limit before meetings are joined again.
const ROOM: f64 = 5.0;
/// News older than this says nothing about now.
const FRESH_MS: i64 = 3 * 60_000;

/// The numbers of the section: the key, the smallest and the largest besides 0, which sets nothing, and the unit.
const NUMBERS: [(&str, i64, i64, &str); 7] = [
    ("maxActive", 1, 50, "meetings"),
    ("maxMinutes", 5, 240, "minutes"),
    ("maxQueue", 1, 200, "meetings"),
    ("audioRetentionHours", 1, 720, "hours"),
    ("transcriptRetentionDays", 1, 3650, "days"),
    ("segmentSeconds", 60, 900, "seconds"),
    ("aloneMinutes", 1, 60, "minutes"),
];
const LIMITS: [&str; 3] = ["cpuLimit", "memoryLimit", "diskLimit"];

pub fn defaults() -> Value {
    json!({
        "off": false, "offPortals": [], "names": {}, "maxActive": 0, "maxMinutes": 0, "maxQueue": 0, "audioRetentionHours": 0,
        "transcriptRetentionDays": 0, "segmentSeconds": 0, "aloneMinutes": 0, "cpuLimit": 95, "memoryLimit": 92, "diskLimit": 95,
        "defaultLanguage": "", "consentMessage": "",
    })
}

fn number(o: &Map<String, Value>, key: &str) -> Option<i64> {
    match o.get(key) {
        None | Some(Value::Null) => Some(0),
        Some(v) => v.as_i64(),
    }
}

/// The checked section; `e` gets what is wrong, by field.
pub fn check(o: &Map<String, Value>, e: &mut FieldErrors) -> Value {
    let text = |key: &str| {
        let typed = o.get(key).and_then(Value::as_str).unwrap_or_default();
        typed.trim().to_owned()
    };
    let mut out = json!({ "off": crate::clock::flag(o, "off") });
    for (key, low, high, unit) in NUMBERS {
        let n = number(o, key).filter(|n| *n == 0 || (low..=high).contains(n));
        if n.is_none() {
            e.insert(key.into(), format!("Use 0 to leave it to each organization, or a whole number from {low} to {high} {unit}."));
        }
        out[key] = json!(n);
    }
    for key in LIMITS {
        let n = number(o, key).filter(|n| (50..=100).contains(n));
        if n.is_none() {
            e.insert(
                key.into(),
                "Use a whole number from 50 to 100 percent.".into(),
            );
        }
        out[key] = json!(n);
    }
    let off = crate::clock::list(o, "offPortals");
    if off.iter().any(|p| !PORTALS.contains(&p.as_str())) {
        e.insert("offPortals".into(), "Choose from the list.".into());
    }
    out["offPortals"] = json!(off);
    let mut names = Map::new();
    let typed = o.get("names").and_then(Value::as_object);
    for portal in PORTALS {
        let name = typed.and_then(|n| n.get(portal)?.as_str()).map(str::trim);
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            continue;
        };
        if name.chars().count() > 60 {
            e.insert(
                format!("names.{portal}"),
                "Use at most 60 characters.".into(),
            );
        }
        names.insert(portal.into(), json!(name));
    }
    out["names"] = Value::Object(names);
    let language = text("defaultLanguage");
    if !LANGUAGES.contains(&language.as_str()) {
        e.insert(
            "defaultLanguage".into(),
            "Choose one of the languages in the list.".into(),
        );
    }
    out["defaultLanguage"] = json!(language);
    let words = text("consentMessage");
    if words.chars().count() > 500 {
        e.insert(
            "consentMessage".into(),
            "Use at most 500 characters.".into(),
        );
    }
    out["consentMessage"] = json!(words);
    out
}

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(KEPT)
}

async fn keep(records: &Records, id: &str, set: Document) -> ApiResult<()> {
    table(records)
        .update_one(doc! { "_id": id }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

async fn row(records: &Records, id: &str) -> ApiResult<Document> {
    let found = table(records).find_one(doc! { "_id": id }).await?;
    Ok(found.unwrap_or_default())
}

async fn section(records: &Records) -> ApiResult<Value> {
    let stored = store::settings(&records.db, SERVER_PLACE).await?;
    let mut all = merged(stored.as_ref());
    Ok(all.remove(SECTION).unwrap_or_else(defaults))
}

/// Why no new meeting is joined, in words; empty when there is room. A processor is busy for a moment all the time, so
/// it counts only when it was at the last look too (`was_hot`).
fn pause(rules: &Value, full: &Full, was_hot: bool, was_paused: bool) -> (String, bool) {
    let over = |key: &str, now: Option<f64>| {
        let limit = rules[key].as_f64().unwrap_or(100.0);
        let limit = if was_paused { limit - ROOM } else { limit };
        now.filter(|n| *n >= limit)
    };
    let hot = over("cpuLimit", Some(full.cpu));
    let parts = [
        ("processor", "busy", hot.filter(|_| was_hot)),
        ("memory", "full", over("memoryLimit", Some(full.memory))),
        ("disk", "full", over("diskLimit", full.disk)),
    ];
    let said: Vec<String> = parts
        .iter()
        .filter_map(|(what, how, n)| n.map(|n| format!("the {what} is {n}% {how}")))
        .collect();
    let why = if said.is_empty() {
        String::new()
    } else {
        format!(
            "The server has no room for another meeting now: {}.",
            said.join(", ")
        )
    };
    (why, hot.is_some())
}

/// Tells the AI portal what counts now; without `anyway` only when that is not what it heard last.
pub async fn tell(records: &Records, anyway: bool) -> ApiResult<()> {
    let mut data = section(records).await?;
    let last = row(records, "told").await?;
    let state = row(records, "pause").await?;
    data["paused"] = json!(state.get_str("why").unwrap_or_default());
    let said = data.to_string();
    if !records.events || (!anyway && last.get_str("said") == Ok(&said)) {
        return Ok(());
    }
    let ev = Envelope::new(TOLD, "tech", "platform", "", 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    keep(records, "told", doc! { "said": said }).await
}

/// Looks at the machine: pauses the joining of meetings when it is too full, and ends the pause.
pub async fn sweep(records: &Records, machine: &Machine) -> Result<(), String> {
    look(records, machine).await.map_err(|e| e.message)
}

async fn look(records: &Records, machine: &Machine) -> ApiResult<()> {
    if let Some(full) = crate::server::full(&records.db, machine).await {
        let last = row(records, "pause").await?;
        let was = last.get_str("why").unwrap_or_default();
        let hot = last.get_bool("hot").unwrap_or(false);
        let (why, hot) = pause(&section(records).await?, &full, hot, !was.is_empty());
        // The numbers in the words change all the time; the pause itself is what counts.
        let why = if !why.is_empty() && !was.is_empty() {
            was.to_owned()
        } else {
            why
        };
        let now = doc! { "why": why, "hot": hot, "cpu": full.cpu, "memory": full.memory, "disk": full.disk };
        keep(records, "pause", now).await?;
    }
    tell(records, false).await
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.kind != HEARD || ev.source != "ai" {
        return Ok(());
    }
    let at = ev.data["at"].as_str().and_then(crate::clock::parse);
    let at = at.unwrap_or_else(now_ms);
    let last = row(records, "health").await?;
    if last.get_i64("at").is_ok_and(|kept| kept >= at) {
        return Ok(());
    }
    let news = doc! { "said": ev.data.to_string(), "at": at };
    keep(records, "health", news).await
}

pub fn router(machine: Machine) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/tech/note-taker", get(page))
        .layer(Extension(machine))
}

async fn page(
    State(s): State<AppState>,
    Extension(machine): Extension<Machine>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    platform(&s, &h, &org).await?;
    let records = &s.records;
    let news = row(records, "health").await?;
    let at = news.get_i64("at").unwrap_or(0);
    let health = news
        .get_str("said")
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t).ok());
    let full = crate::server::full(&records.db, &machine).await;
    let state = row(records, "pause").await?;
    let named = |id: &str| {
        let app = catalog().apps.iter().find(|a| a.id == id);
        json!({ "id": id, "name": app.map_or(id, |a| a.name.as_str()) })
    };
    Ok(Json(json!({
        "settings": section(records).await?, "health": health, "heardAt": (at > 0).then(|| format(at)),
        "fresh": now_ms() - at < FRESH_MS, "paused": state.get_str("why").unwrap_or_default(),
        "server": full.map(|f| json!({ "cpu": f.cpu, "memory": f.memory, "disk": f.disk })),
        "portals": PORTALS.map(named),
        "history": trail::of(records, SERVER_PLACE, &format!("settings:{SECTION}")).await?,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tech;
    use crate::tests::{ORG, world_with};
    use axum::http::{Method, StatusCode};
    use futures::TryStreamExt;

    fn full(cpu: f64, memory: f64, disk: f64) -> Full {
        Full {
            cpu,
            memory,
            disk: Some(disk),
        }
    }

    #[test]
    fn a_full_server_pauses_and_needs_some_room_to_go_on() {
        let rules = defaults();
        let why = |f: &Full, hot: bool, paused: bool| pause(&rules, f, hot, paused).0;
        assert_eq!(why(&full(10.0, 50.0, 60.0), false, false), "");
        // One busy look at the processor is nothing; two are.
        assert_eq!(
            pause(&rules, &full(99.0, 50.0, 60.0), false, false),
            (String::new(), true)
        );
        assert!(why(&full(99.0, 50.0, 60.0), true, false).contains("processor is 99% busy"));
        let both = why(&full(10.0, 93.0, 96.0), false, false);
        assert!(
            both.contains("the memory is 93% full, the disk is 96% full"),
            "{both}"
        );
        // 90% would not have paused it, but it does not end the pause either.
        assert_eq!(why(&full(10.0, 90.0, 60.0), false, false), "");
        assert_ne!(why(&full(10.0, 90.0, 60.0), false, true), "");
        assert_eq!(why(&full(10.0, 80.0, 60.0), false, true), "");
        let blind = Full {
            cpu: 1.0,
            memory: 1.0,
            disk: None,
        };
        assert_eq!(why(&blind, false, false), "");
    }

    #[test]
    fn the_section_is_checked() {
        let read = |v: Value| {
            let mut e = FieldErrors::new();
            let out = check(v.as_object().unwrap(), &mut e);
            (out, e)
        };
        let (out, e) = read(defaults());
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(out, defaults());
        let (_, e) = read(json!({
            "maxActive": 51, "maxMinutes": 4, "maxQueue": 1.5, "cpuLimit": 40, "memoryLimit": 92, "diskLimit": 101, "offPortals": ["shop"],
            "names": { "crm": "x".repeat(61) }, "defaultLanguage": "fr", "consentMessage": "x".repeat(501),
        }));
        let wrong: Vec<&str> = e.keys().map(String::as_str).collect();
        assert_eq!(wrong.len(), 9, "{wrong:?}");
        assert!(wrong.contains(&"names.crm"));
    }

    async fn told(records: &Records) -> Vec<Value> {
        let outbox = records.db.collection::<Document>(OUTBOX);
        let rows = outbox.find(doc! { "routingKey": TOLD }).await.unwrap();
        let rows: Vec<Document> = rows.try_collect().await.unwrap();
        let body =
            |d: &Document| -> Value { serde_json::from_str(d.get_str("body").unwrap()).unwrap() };
        rows.iter().map(|d| body(d)["data"].clone()).collect()
    }

    #[tokio::test]
    async fn the_platform_team_rules_the_note_taker_and_sees_how_it_does() {
        let machine = Machine(crate::server::tests::pretend);
        let tech = Tech {
            machine: machine.clone(),
            ..Tech::default()
        };
        let w = world_with(tech, true).await;
        let (s, _) = w.call(&w.owner, Method::GET, "/note-taker", None).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let (s, r) = w.call(&w.root, Method::GET, "/note-taker", None).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(
            (&r["health"], &r["fresh"], &r["paused"]),
            (&Value::Null, &json!(false), &json!(""))
        );
        assert_eq!(r["server"]["memory"], 75.0);
        assert_eq!(r["portals"][1]["id"], "bookings");

        // The memory is 75% full: a limit of 70 pauses, and a limit of 90 ends it.
        let save = async |memory: i64| {
            let mut body = defaults();
            body["memoryLimit"] = json!(memory);
            body["diskLimit"] = json!(100);
            body["maxMinutes"] = json!(60);
            body["offPortals"] = json!(["crm"]);
            let (s, r) = w
                .call(&w.root, Method::PUT, "/settings/note-taker", Some(body))
                .await;
            assert_eq!(s, StatusCode::OK, "{r}");
            sweep(&w.h.records, &machine).await.unwrap();
            told(&w.h.records).await.pop().unwrap()
        };
        let first = save(70).await;
        assert_eq!(
            (&first["maxMinutes"], &first["offPortals"]),
            (&json!(60), &json!(["crm"]))
        );
        assert!(
            first["paused"].as_str().unwrap().contains("75% full"),
            "{first}"
        );
        let so_far = told(&w.h.records).await.len();
        sweep(&w.h.records, &machine).await.unwrap();
        assert_eq!(told(&w.h.records).await.len(), so_far, "nothing new");
        assert_eq!(save(90).await["paused"], "");

        let news = |minute: u32, cost: f64| {
            let data = json!({ "at": format!("2026-12-24T10:{minute:02}:00Z"), "service": { "reachable": true }, "costUsd": cost });
            Envelope::new(HEARD, "ai", "platform", "", 0, data)
        };
        w.h.send(news(5, 0.5)).await;
        // Older news that comes late changes nothing.
        w.h.send(news(4, 0.1)).await;
        let (_, r) = w.call(&w.root, Method::GET, "/note-taker", None).await;
        assert_eq!(r["health"]["costUsd"], 0.5);
        assert_eq!(r["settings"]["maxMinutes"], 60);
        assert_eq!(r["history"][0]["by"], "root@dashapp.cloud");
        assert_eq!(
            r["history"][0]["what"],
            "Note taker: memory limit from 70 to 90"
        );
        let (_, own) = w.call(&w.owner, Method::GET, "/settings", None).await;
        assert!(own["settings"].get(SECTION).is_none(), "{ORG} sees it");
        w.h.drop().await;
    }
}
