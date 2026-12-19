//! This portal's own collections, beside the engine's records: product events and the sessions rolled up from them,
//! ingestion keys, and the state of alerts and mails (kept apart from the records so an hourly check does not make
//! a new version, and an event, of every alert).

use crate::ingest::{SessionDelta, StoredEvent};
use crate::product::{Ev, Sess};
use crate::visit::Visit;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const EVENTS: &str = "_product_events";
pub const SESSIONS: &str = "_product_sessions";
pub const KEYS: &str = "_ingest_keys";
pub const ALERT_STATE: &str = "_alert_state";
pub const MAIL_STATE: &str = "_mail_state";
pub const MAIL_SETTINGS: &str = "_mail_settings";
/// The most events or sessions one read takes; a busier period is read up to here and the answer says so.
pub const MAX_ROWS: i64 = 200_000;

pub fn now() -> i64 {
    DateTime::now().timestamp_millis()
}

pub fn coll(db: &Database, name: &str) -> mongodb::Collection<Document> {
    db.collection::<Document>(name)
}

pub fn index(keys: Document, unique: bool) -> IndexModel {
    IndexModel::builder()
        .keys(keys)
        .options(IndexOptions::builder().unique(unique).build())
        .build()
}

/// Documents go by themselves this long after their `field`.
pub fn gone_after(field: &str, kept: Duration) -> IndexModel {
    let mut keys = Document::new();
    keys.insert(field, 1);
    IndexModel::builder()
        .keys(keys)
        .options(IndexOptions::builder().expire_after(kept).build())
        .build()
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    coll(db, EVENTS)
        .create_indexes([
            index(doc! { "orgId": 1, "deviceId": 1, "clientEventId": 1 }, true),
            index(doc! { "orgId": 1, "occurredAt": -1 }, false),
            index(doc! { "orgId": 1, "eventName": 1, "occurredAt": -1 }, false),
            index(doc! { "orgId": 1, "sessionId": 1, "occurredAt": 1 }, false),
            index(doc! { "orgId": 1, "userId": 1, "occurredAt": -1 }, false),
            index(doc! { "orgId": 1, "deviceId": 1, "occurredAt": -1 }, false),
            index(
                doc! { "orgId": 1, "screenName": 1, "occurredAt": -1 },
                false,
            ),
        ])
        .await?;
    coll(db, SESSIONS)
        .create_indexes([
            index(doc! { "orgId": 1, "sessionId": 1 }, true),
            index(doc! { "orgId": 1, "startedAt": -1 }, false),
            index(doc! { "orgId": 1, "userId": 1, "startedAt": -1 }, false),
            index(doc! { "orgId": 1, "deviceId": 1, "startedAt": 1 }, false),
        ])
        .await?;
    coll(db, KEYS)
        .create_indexes([
            index(doc! { "hash": 1 }, true),
            index(doc! { "orgId": 1, "sourceId": 1 }, false),
        ])
        .await?;
    for name in [ALERT_STATE, MAIL_STATE] {
        coll(db, name)
            .create_index(index(doc! { "orgId": 1, "recordId": 1 }, true))
            .await?;
    }
    coll(db, MAIL_SETTINGS)
        .create_index(index(doc! { "orgId": 1 }, true))
        .await?;
    crate::activity::ensure_indexes(db).await?;
    crate::worktime::ensure_indexes(db).await?;
    crate::dashboards::ensure_indexes(db).await?;
    crate::team_targets::ensure_indexes(db).await?;
    crate::planner::ensure_indexes(db).await?;
    crate::known::ensure_indexes(db).await?;
    crate::jobs::ensure_indexes(db).await?;
    crate::storage::ensure_indexes(db).await?;
    crate::installs::ensure_indexes(db).await?;
    crate::facts::ensure_indexes(db).await?;
    crate::readings::ensure_indexes(db).await?;
    crate::link_clicks::ensure_indexes(db).await?;
    coll(db, crate::history::VERSIONS)
        .create_index(index(doc! { "orgId": 1, "version": 1 }, true))
        .await?;
    coll(db, crate::access::GRANTS)
        .create_index(index(doc! { "orgId": 1, "email": 1, "endsAt": -1 }, false))
        .await?;
    crate::health::ensure_indexes(db).await
}

/// An organization the super-admin deleted: its keys stop working and its mails stop. Its data stays until purged,
/// as the engine keeps its records.
pub async fn close_org(db: &Database, org: &str) -> Result<(), mongodb::error::Error> {
    coll(db, KEYS)
        .update_many(
            doc! { "orgId": org, "revokedAt": Bson::Null },
            doc! { "$set": { "revokedAt": DateTime::now() } },
        )
        .await?;
    coll(db, MAIL_SETTINGS)
        .update_many(doc! { "orgId": org }, doc! { "$set": { "enabled": false } })
        .await?;
    Ok(())
}

/// Whether the organization still exists (the engine's `_orgs`).
pub async fn org_exists(db: &Database, org: &str) -> bool {
    coll(db, "_orgs")
        .find_one(doc! { "_id": org })
        .await
        .ok()
        .flatten()
        .is_some()
}

fn opt_str(v: Option<&String>) -> Bson {
    v.map_or(Bson::Null, |s| Bson::String(s.clone()))
}

pub fn event_doc(org: &str, source: &str, e: &StoredEvent) -> Document {
    doc! {
        "_id": uuid_like(),
        "orgId": org, "sourceId": source,
        "userId": opt_str(e.user_id.as_ref()), "deviceId": &e.device_id,
        "clientEventId": &e.client_event_id, "sessionId": &e.session_id, "eventName": &e.event_name,
        "platform": &e.platform, "appVersion": &e.app_version, "osVersion": &e.os_version, "deviceType": &e.device_type,
        "screenName": &e.screen_name, "previousScreen": &e.previous_screen, "path": &e.path, "title": &e.title,
        "elementId": &e.element_id, "elementType": &e.element_type, "elementName": &e.element_name,
        "elementText": &e.element_text, "targetHref": &e.target_href,
        "durationMs": e.duration_ms.map_or(Bson::Null, Bson::Int64),
        "properties": mongodb::bson::to_bson(&e.properties).unwrap_or(Bson::Document(Document::new())),
        "occurredAt": DateTime::from_millis(e.occurred_at),
        "receivedAt": DateTime::now(),
    }
}

/// A random id for this portal's own documents.
pub fn uuid_like() -> String {
    use rand::RngExt;
    let mut b = [0u8; 16];
    rand::rng().fill(&mut b[..]);
    hex::encode(b)
}

/// Two requests that make the same document at once: one wins, the other is told so.
pub fn is_duplicate(e: &mongodb::error::Error) -> bool {
    use mongodb::error::{ErrorKind, WriteFailure};
    matches!(e.kind.as_ref(), ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
        || matches!(e.kind.as_ref(), ErrorKind::Command(c) if c.code == 11000)
}

/// Stores a batch, one upsert per (device, client id); answers the events that were new.
pub async fn store_events(
    db: &Database,
    org: &str,
    source: &str,
    events: &[StoredEvent],
) -> Result<Vec<StoredEvent>, mongodb::error::Error> {
    let c = coll(db, EVENTS);
    let mut fresh = Vec::new();
    for e in events {
        let r = c
            .update_one(
                doc! { "orgId": org, "deviceId": &e.device_id, "clientEventId": &e.client_event_id },
                doc! { "$setOnInsert": event_doc(org, source, e) },
            )
            .upsert(true)
            .await;
        match r {
            Ok(r) if r.upserted_id.is_some() => fresh.push(e.clone()),
            Ok(_) => {}
            // The same event in two requests at once: the other one stored it.
            Err(e) if is_duplicate(&e) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(fresh)
}

/// A client value, never read as a field path or an operator inside the update pipeline.
fn lit(v: impl Into<Bson>) -> Document {
    doc! { "$literal": v.into() }
}

fn or_keep(value: &str, field: &str) -> Bson {
    if value.is_empty() {
        Bson::Document(doc! { "$ifNull": [format!("${field}"), ""] })
    } else {
        Bson::Document(lit(value))
    }
}

fn added(field: &str, by: i64) -> Document {
    doc! { "$add": [{ "$ifNull": [format!("${field}"), 0_i64] }, by] }
}

fn screen_fields(set: &mut Document, at: Option<&crate::ingest::ScreenAt>, kind: &str) {
    let screen = format!("{kind}Screen");
    let time = format!("{kind}At");
    let Some(at) = at else {
        set.insert(&screen, doc! { "$ifNull": [format!("${screen}"), ""] });
        set.insert(&time, doc! { "$ifNull": [format!("${time}"), Bson::Null] });
        return;
    };
    let when = DateTime::from_millis(at.at);
    let beats = if kind == "entry" {
        doc! { "$lt": [lit(when), format!("${time}")] }
    } else {
        doc! { "$gte": [lit(when), format!("${time}")] }
    };
    let unset = doc! { "$eq": [{ "$ifNull": [format!("${time}"), Bson::Null] }, Bson::Null] };
    let wins = doc! { "$or": [unset, beats] };
    set.insert(
        &screen,
        doc! { "$cond": [wins.clone(), lit(at.screen.as_str()), format!("${screen}")] },
    );
    set.insert(
        &time,
        doc! { "$cond": [wins, lit(when), format!("${time}")] },
    );
}

/// How the visit arrived is told once: the first batch that says so decides, and its fields stay together.
fn visit_fields(set: &mut Document, v: &Visit, browser: bool) {
    let told = doc! { "$gt": [{ "$ifNull": ["$channel", ""] }, ""] };
    for (field, value) in [
        ("channel", &v.channel),
        ("source", &v.source),
        ("medium", &v.medium),
        ("campaign", &v.campaign),
        ("term", &v.term),
        ("content", &v.content),
        ("referrer", &v.referrer),
        ("landing", &v.landing),
    ] {
        let kept = doc! { "$ifNull": [format!("${field}"), ""] };
        set.insert(
            field,
            doc! { "$cond": [told.clone(), kept, lit(value.as_str())] },
        );
    }
    set.insert("country", or_keep(&v.country, "country"));
    set.insert("language", or_keep(&v.language, "language"));
    let (b, os) = if browser {
        (v.browser.as_str(), v.os.as_str())
    } else {
        ("", "")
    };
    set.insert("browser", or_keep(b, "browser"));
    set.insert("os", or_keep(os, "os"));
}

/// The update pipeline that folds one delta into its session: an upsert, so the first batch creates it.
pub fn session_update(org: &str, source: &str, d: &SessionDelta, visit: &Visit) -> Vec<Document> {
    // Only a browser's User-Agent describes the person's device; a server's describes the server.
    let browser = matches!(d.platform.as_str(), "web" | "mweb");
    let device = match (d.device_type.as_str(), browser) {
        ("", true) => visit.device.as_str(),
        (told, _) => told,
    };
    let first = DateTime::from_millis(d.first);
    let last = DateTime::from_millis(d.last);
    let mut set = doc! {
        "orgId": lit(org),
        "sourceId": { "$ifNull": ["$sourceId", lit(source)] },
        "deviceId": { "$ifNull": ["$deviceId", lit(d.device_id.as_str())] },
        "userId": d.user_id.as_ref().map_or_else(|| Bson::Document(doc! { "$ifNull": ["$userId", Bson::Null] }), |u| Bson::Document(lit(u.as_str()))),
        "platform": or_keep(&d.platform, "platform"),
        "appVersion": or_keep(&d.app_version, "appVersion"),
        "osVersion": or_keep(&d.os_version, "osVersion"),
        "deviceType": or_keep(device, "deviceType"),
        "startedAt": { "$min": [{ "$ifNull": ["$startedAt", lit(first)] }, lit(first)] },
        "endedAt": { "$max": [{ "$ifNull": ["$endedAt", lit(last)] }, lit(last)] },
        "events": added("events", d.events),
        "screenViews": added("screenViews", d.screen_views),
        "clicks": added("clicks", d.clicks),
        "errorCount": added("errorCount", d.errors),
        "frustrationCount": added("frustrationCount", d.frustrations),
        "foregroundMs": added("foregroundMs", d.foreground),
    };
    visit_fields(&mut set, visit, browser);
    screen_fields(&mut set, d.entry.as_ref(), "entry");
    screen_fields(&mut set, d.exit.as_ref(), "exit");
    vec![
        doc! { "$set": set },
        doc! { "$set": { "durationMs": { "$subtract": ["$endedAt", "$startedAt"] } } },
    ]
}

pub async fn roll_up(
    db: &Database,
    org: &str,
    source: &str,
    deltas: &[SessionDelta],
    visit: &Visit,
) -> Result<(), mongodb::error::Error> {
    let c = coll(db, SESSIONS);
    for d in deltas {
        let fold = || {
            c.update_one(
                doc! { "orgId": org, "sessionId": &d.session_id },
                session_update(org, source, d, visit),
            )
            .upsert(true)
        };
        match fold().await {
            // Another request made the session in this moment: the second try adds to it.
            Err(e) if is_duplicate(&e) => fold().await?,
            other => other?,
        };
    }
    Ok(())
}

// ---- Reads ----

pub fn s(d: &Document, k: &str) -> String {
    d.get_str(k).unwrap_or_default().to_owned()
}

pub fn ms(d: &Document, k: &str) -> i64 {
    d.get_datetime(k).map_or(0, |t| t.timestamp_millis())
}

pub fn int(d: &Document, k: &str) -> i64 {
    match d.get(k) {
        Some(Bson::Int64(n)) => *n,
        Some(Bson::Int32(n)) => i64::from(*n),
        Some(Bson::Double(n)) => *n as i64,
        _ => 0,
    }
}

pub fn ev_of(d: &Document) -> Ev {
    Ev {
        user: d.get_str("userId").ok().map(str::to_owned),
        device: s(d, "deviceId"),
        session: s(d, "sessionId"),
        name: s(d, "eventName"),
        platform: s(d, "platform"),
        app_version: s(d, "appVersion"),
        screen: s(d, "screenName"),
        previous: s(d, "previousScreen"),
        element_id: s(d, "elementId"),
        element_name: s(d, "elementName"),
        element_type: s(d, "elementType"),
        duration: match d.get("durationMs") {
            Some(Bson::Int64(n)) => Some(*n),
            Some(Bson::Int32(n)) => Some(i64::from(*n)),
            _ => None,
        },
        at: ms(d, "occurredAt"),
    }
}

pub fn sess_of(d: &Document) -> Sess {
    Sess {
        id: s(d, "sessionId"),
        user: d.get_str("userId").ok().map(str::to_owned),
        device: s(d, "deviceId"),
        platform: s(d, "platform"),
        app_version: s(d, "appVersion"),
        os_version: s(d, "osVersion"),
        device_type: s(d, "deviceType"),
        started: ms(d, "startedAt"),
        ended: ms(d, "endedAt"),
        foreground: d.get("foregroundMs").map(|_| int(d, "foregroundMs")),
        events: int(d, "events"),
        screen_views: int(d, "screenViews"),
        clicks: int(d, "clicks"),
        errors: int(d, "errorCount"),
        frustrations: int(d, "frustrationCount"),
        entry: s(d, "entryScreen"),
        exit: s(d, "exitScreen"),
        visit: Visit {
            channel: s(d, "channel"),
            source: s(d, "source"),
            medium: s(d, "medium"),
            campaign: s(d, "campaign"),
            term: s(d, "term"),
            content: s(d, "content"),
            referrer: s(d, "referrer"),
            landing: s(d, "landing"),
            browser: s(d, "browser"),
            os: s(d, "os"),
            device: String::new(),
            country: s(d, "country"),
            language: s(d, "language"),
        },
    }
}

/// The narrowing of a read besides its time: one platform, one app version.
#[derive(Debug, Clone, Default)]
pub struct Narrow {
    pub platform: Option<String>,
    pub app_version: Option<String>,
}

impl Narrow {
    pub fn apply(&self, f: &mut Document) {
        if let Some(p) = &self.platform {
            f.insert("platform", p);
        }
        if let Some(v) = &self.app_version {
            f.insert("appVersion", v);
        }
    }
}

const EVENT_FIELDS: [&str; 13] = [
    "userId",
    "deviceId",
    "sessionId",
    "eventName",
    "platform",
    "appVersion",
    "screenName",
    "previousScreen",
    "elementId",
    "elementName",
    "elementType",
    "durationMs",
    "occurredAt",
];

/// Events of `[from, to)`, narrowed and matched by `extra`, oldest first; and whether the read stopped at the cap.
pub async fn events_between(
    db: &Database,
    org: &str,
    from: i64,
    to: i64,
    narrow: &Narrow,
    extra: Document,
) -> Result<(Vec<Ev>, bool), mongodb::error::Error> {
    let mut f = doc! { "orgId": org, "occurredAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    narrow.apply(&mut f);
    f.extend(extra);
    let mut projection = Document::new();
    for k in EVENT_FIELDS {
        projection.insert(k, 1);
    }
    let rows: Vec<Document> = coll(db, EVENTS)
        .find(f)
        .projection(projection)
        .sort(doc! { "occurredAt": 1 })
        .limit(MAX_ROWS)
        .await?
        .try_collect()
        .await?;
    let truncated = rows.len() as i64 >= MAX_ROWS;
    Ok((rows.iter().map(ev_of).collect(), truncated))
}

/// Sessions that began in `[from, to)`, narrowed and matched by `extra`, newest first; and whether the read stopped
/// at the cap.
pub async fn sessions_between(
    db: &Database,
    org: &str,
    from: i64,
    to: i64,
    narrow: &Narrow,
    extra: Document,
) -> Result<(Vec<Sess>, bool), mongodb::error::Error> {
    let mut f = doc! { "orgId": org, "startedAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    narrow.apply(&mut f);
    f.extend(extra);
    let rows: Vec<Document> = coll(db, SESSIONS)
        .find(f)
        .sort(doc! { "startedAt": -1 })
        .limit(MAX_ROWS)
        .await?
        .try_collect()
        .await?;
    let truncated = rows.len() as i64 >= MAX_ROWS;
    Ok((rows.iter().map(sess_of).collect(), truncated))
}

/// The person each of these devices was last signed in on, over the whole kept history.
pub async fn device_owners(
    db: &Database,
    org: &str,
    devices: &[String],
) -> Result<HashMap<String, String>, mongodb::error::Error> {
    if devices.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<Document> = coll(db, EVENTS)
        .aggregate([
            doc! { "$match": { "orgId": org, "deviceId": { "$in": devices }, "userId": { "$ne": Bson::Null } } },
            doc! { "$sort": { "deviceId": 1, "occurredAt": 1 } },
            doc! { "$group": { "_id": "$deviceId", "user": { "$last": "$userId" } } },
        ])
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            Some((
                r.get_str("_id").ok()?.to_owned(),
                r.get_str("user").ok()?.to_owned(),
            ))
        })
        .collect())
}

/// Device owners for a set of events: who signed in on each device inside them, completed from history for devices
/// only ever signed out there.
pub async fn owners_for(
    db: &Database,
    org: &str,
    evs: &[Ev],
) -> Result<HashMap<String, String>, mongodb::error::Error> {
    let mut owners = crate::product::owners_from(evs);
    let unowned: Vec<String> = evs
        .iter()
        .filter(|e| e.user.is_none() && !owners.contains_key(&e.device))
        .map(|e| e.device.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    owners.extend(device_owners(db, org, &unowned).await?);
    Ok(owners)
}

/// Device owners for a set of sessions.
pub async fn session_owners(
    db: &Database,
    org: &str,
    sessions: &[Sess],
) -> Result<HashMap<String, String>, mongodb::error::Error> {
    let devices: Vec<String> = sessions
        .iter()
        .filter(|s| s.user.is_none())
        .map(|s| s.device.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    device_owners(db, org, &devices).await
}

/// Of these people, the ones the app saw before `before`, by person or by device.
pub async fn seen_before(
    db: &Database,
    org: &str,
    actors: &[String],
    before: i64,
) -> Result<HashSet<String>, mongodb::error::Error> {
    let (devices, users): (Vec<&String>, Vec<&String>) =
        actors.iter().partition(|a| crate::product::is_visitor(a));
    let devices: Vec<String> = devices.iter().map(|a| a[2..].to_owned()).collect();
    let users: Vec<String> = users.into_iter().cloned().collect();
    let earlier = DateTime::from_millis(before);
    let mut out = HashSet::new();
    if !users.is_empty() {
        for v in coll(db, EVENTS)
            .distinct("userId", doc! { "orgId": org, "occurredAt": { "$lt": earlier }, "userId": { "$in": &users } })
            .await?
        {
            if let Bson::String(u) = v {
                out.insert(u);
            }
        }
    }
    if !devices.is_empty() {
        for v in coll(db, EVENTS)
            .distinct("deviceId", doc! { "orgId": org, "occurredAt": { "$lt": earlier }, "deviceId": { "$in": &devices } })
            .await?
        {
            if let Bson::String(d) = v {
                out.insert(crate::product::visitor_key(&d));
            }
        }
    }
    Ok(out)
}
