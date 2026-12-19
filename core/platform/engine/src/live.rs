//! Live push to the browser (README "Live push"): server-sent events at `GET /api/o/:org/live`. The engine pushes
//! job progress (`job`) and record changes (`record`); an extension pushes its own events with [`Live::publish`].
//! Every event names who may see it ([`Audience`]) and the stream of each person only carries theirs.
//!
//! Events reach the streams of this replica at once. With several replicas, [`relay`] (started by `serve`) copies
//! them through a capped collection (`_live`), so a person whose stream is on another replica gets them too.

use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::http::{AppState, limited};
use crate::tenancy::OrgAccess;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures::Stream;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::{CreateCollectionOptions, CursorType};
use mongodb::{Collection, Database};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;

/// The capped collection that carries events between replicas.
pub const LIVE: &str = "_live";
/// Live streams one person may hold open per organization (browser tabs).
pub const MAX_STREAMS: usize = 8;
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// How often an open stream checks that its person may still open the organization.
const RECHECK: Duration = Duration::from_secs(60);
const BUFFER: usize = 1024;
const RELAY_BYTES: i64 = 16 * 1024 * 1024;
/// Tells every stream (nobody's browser) that someone was signed out or lost access: check again now.
const LOOK_AGAIN: &str = "engine.look-again";

/// Who may see an event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Audience {
    /// Every member of the organization who may open this portal.
    pub everyone: bool,
    /// Owners, admins and platform admins.
    pub admins: bool,
    /// These people (emails).
    pub people: Vec<String>,
}

impl Audience {
    /// Everyone in the organization.
    pub fn everyone() -> Self {
        Self {
            everyone: true,
            ..Self::default()
        }
    }

    /// Owners, admins and platform admins only.
    pub fn admins() -> Self {
        Self {
            admins: true,
            ..Self::default()
        }
    }

    /// These people, and the organization's admins.
    pub fn people<I, S>(emails: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            admins: true,
            people: emails.into_iter().map(Into::into).collect(),
            everyone: false,
        }
    }

    /// May this viewer see the event?
    pub fn includes(&self, email: &str, admin: bool) -> bool {
        self.everyone || (self.admins && admin) || self.people.iter().any(|p| p == email)
    }

    fn json(&self) -> Value {
        json!({ "everyone": self.everyone, "admins": self.admins, "people": self.people })
    }

    fn from_json(v: &Value) -> Self {
        Self {
            everyone: v["everyone"].as_bool().unwrap_or(false),
            admins: v["admins"].as_bool().unwrap_or(false),
            people: v["people"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// One event for the browser: its SSE name (`job`, `record`, `<portal>.<name>`) and JSON data.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveEvent {
    pub org: String,
    pub name: String,
    pub data: Value,
    pub audience: Audience,
}

/// The hub every stream of this replica listens to. Cheap to clone.
#[derive(Clone)]
pub struct Live {
    tx: broadcast::Sender<Arc<LiveEvent>>,
    /// Open streams per `org|email`.
    streams: Arc<Mutex<HashMap<String, usize>>>,
    relay: Arc<AtomicBool>,
    db: Database,
    portal: Arc<str>,
    /// Who was signed out: shared with the check of every request ([`crate::auth`]), told to other replicas here.
    pub(crate) revoked: Arc<crate::revoked::Revoked>,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("listeners", &self.tx.receiver_count())
            .finish_non_exhaustive()
    }
}

impl Live {
    pub fn new(db: &Database, portal: &str) -> Self {
        Self {
            tx: broadcast::channel(BUFFER).0,
            streams: Arc::new(Mutex::new(HashMap::new())),
            relay: Arc::new(AtomicBool::new(false)),
            db: db.clone(),
            portal: portal.into(),
            revoked: Arc::default(),
        }
    }

    /// [`Live::new`] that shares who was signed out.
    pub(crate) fn knowing(mut self, revoked: Arc<crate::revoked::Revoked>) -> Self {
        self.revoked = revoked;
        self
    }

    /// The open streams of `email` (or, without one, of everybody in `org`) check now whether they may go on, on
    /// every replica.
    pub(crate) async fn look_again(&self, org: &str, email: &str) {
        self.send(LiveEvent {
            org: org.to_owned(),
            name: LOOK_AGAIN.to_owned(),
            data: json!({ "email": email }),
            audience: Audience::default(),
        })
        .await;
    }

    /// Pushes `<portal>.<name>` with `data` to the streams of `audience` in `org`. Best effort: nobody listening
    /// is not an error, and a failed relay write is only logged.
    pub async fn publish(&self, org: &str, name: &str, data: Value, audience: Audience) {
        let name = format!("{}.{name}", self.portal);
        self.send(LiveEvent {
            org: org.to_owned(),
            name,
            data,
            audience,
        })
        .await;
    }

    /// Pushes an engine event (`job`, `record`).
    pub(crate) async fn send(&self, ev: LiveEvent) {
        if self.relay.load(Ordering::Relaxed) {
            let row = doc! {
                "origin": crate::instance(),
                "org": &ev.org,
                "name": &ev.name,
                "body": json!({ "data": ev.data, "audience": ev.audience.json() }).to_string(),
                "at": DateTime::now(),
            };
            if let Err(e) = self.coll().insert_one(row).await {
                tracing::warn!(error = %e, "relaying a live event failed");
            }
        }
        let _ = self.tx.send(Arc::new(ev));
    }

    /// Listens to every event of this replica (and, with the relay on, of the others).
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<LiveEvent>> {
        self.tx.subscribe()
    }

    fn coll(&self) -> Collection<Document> {
        self.db.collection(LIVE)
    }

    /// Opens one more stream for `key`; `None` when it already has [`MAX_STREAMS`].
    fn open(&self, key: String) -> Option<StreamSlot> {
        let mut map = self
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let n = map.entry(key.clone()).or_insert(0);
        if *n >= MAX_STREAMS {
            return None;
        }
        *n += 1;
        Some(StreamSlot {
            key,
            streams: self.streams.clone(),
        })
    }
}

/// One open stream, counted until dropped.
struct StreamSlot {
    key: String,
    streams: Arc<Mutex<HashMap<String, usize>>>,
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        let mut map = self
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(n) = map.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                map.remove(&self.key);
            }
        }
    }
}

/// Creates the relay's capped collection (once) and copies events written by other replicas to this one's
/// streams until the process ends. Turns relaying on for [`Live::send`].
pub async fn relay(live: Live) {
    let db = live.db.clone();
    let names = db.list_collection_names().await.unwrap_or_default();
    if !names.iter().any(|n| n == LIVE) {
        let created = db
            .create_collection(LIVE)
            .with_options(
                CreateCollectionOptions::builder()
                    .capped(true)
                    .size(RELAY_BYTES as u64)
                    .build(),
            )
            .await;
        if let Err(e) = created {
            // Another replica may have created it at the same moment.
            tracing::debug!(error = %e, "creating the live relay collection");
        }
    }
    live.relay.store(true, Ordering::Relaxed);
    loop {
        if let Err(e) = tail(&live).await {
            tracing::warn!(error = %e, "live relay interrupted; resuming");
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Follows `_live` from now on (a tailable cursor) and re-broadcasts events of other replicas.
async fn tail(live: &Live) -> Result<(), mongodb::error::Error> {
    use futures::StreamExt;
    // A marker row so the cursor starts at the end and a capped collection is never empty.
    let marker = live
        .coll()
        .insert_one(doc! { "origin": crate::instance(), "marker": true, "at": DateTime::now() })
        .await?;
    let mut cursor = live
        .coll()
        .find(doc! { "_id": { "$gt": marker.inserted_id } })
        .cursor_type(CursorType::TailableAwait)
        .max_await_time(Duration::from_secs(10))
        .await?;
    while let Some(row) = cursor.next().await {
        let row = row?;
        if row.get_str("origin").ok() == Some(crate::instance()) || row.get_bool("marker").is_ok() {
            continue;
        }
        let body: Value = row
            .get_str("body")
            .ok()
            .and_then(|b| serde_json::from_str(b).ok())
            .unwrap_or(Value::Null);
        if row.get_str("name").ok() == Some(LOOK_AGAIN) {
            live.revoked.refresh(&live.db).await;
        }
        let _ = live.tx.send(Arc::new(LiveEvent {
            org: row.get_str("org").unwrap_or_default().to_owned(),
            name: row.get_str("name").unwrap_or_default().to_owned(),
            data: body["data"].clone(),
            audience: Audience::from_json(&body["audience"]),
        }));
    }
    Ok(())
}

/// The viewer of a stream.
struct Viewer {
    org: String,
    user: User,
    admin: bool,
    /// The modules whose records they may see, when they may open only some pages.
    modules: Option<Vec<String>>,
}

impl Viewer {
    /// Is this `LOOK_AGAIN` about them?
    fn concerned(&self, ev: &LiveEvent) -> bool {
        match ev.data["email"].as_str() {
            Some(email) if !email.is_empty() => email == self.user.email,
            _ => ev.org == self.org,
        }
    }

    fn new(org: &str, user: User, access: &OrgAccess, modules: Option<Vec<String>>) -> Self {
        let admin = !limited(&user, access);
        Self {
            org: org.to_owned(),
            user,
            admin,
            modules,
        }
    }

    /// The event as this viewer gets it, if they may see it. A job gets `mine` and `canCancel` for them.
    fn frame(&self, ev: &LiveEvent) -> Option<Event> {
        if ev.org != self.org || !ev.audience.includes(&self.user.email, self.admin) {
            return None;
        }
        // What a portal pushes itself says nothing of the page it is for.
        if let Some(open) = &self.modules
            && ev.name != "job"
            && !open
                .iter()
                .any(|m| ev.name == "record" && ev.data["module"] == m.as_str())
        {
            return None;
        }
        let data = if ev.name == "job" {
            crate::jobs::for_viewer(ev.data.clone(), &self.user.email, self.admin)
        } else {
            ev.data.clone()
        };
        Some(Event::default().event(&ev.name).data(data.to_string()))
    }
}

/// `GET /api/o/:org/live`: a server-sent event stream of the organization's live events for the signed-in person.
pub async fn stream(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Response> {
    let (user, access) = s.org(&headers, &org).await?;
    let live = s.records.live.clone();
    let slot = live.open(format!("{org}|{}", user.email)).ok_or_else(|| {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many live connections. Close a tab and try again.",
        )
    })?;
    let modules = crate::access::modules(&s.records, &user, &org).await?;
    let viewer = Viewer::new(&org, user, &access, modules);
    let ready = Event::default().event("ready").data(
        json!({ "org": org, "at": DateTime::now().try_to_rfc3339_string().unwrap_or_default() })
            .to_string(),
    );
    let rx = live.subscribe();
    let events = frames(s, headers, viewer, rx, slot, ready);
    let mut res = Sse::new(events)
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response();
    res.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(res)
}

struct StreamState {
    s: AppState,
    /// The sign-in the stream was opened with.
    headers: HeaderMap,
    viewer: Viewer,
    rx: broadcast::Receiver<Arc<LiveEvent>>,
    _slot: StreamSlot,
    first: Option<Event>,
    recheck: tokio::time::Interval,
}

impl StreamState {
    /// Is the person still signed in and allowed here? Also takes over what they may see now.
    async fn may_go_on(&mut self) -> bool {
        let records = &self.s.records;
        let Ok((user, access)) = self.s.org(&self.headers, &self.viewer.org).await else {
            return false; // signed out, removed, or the database is down
        };
        let Ok(modules) = crate::access::modules(records, &user, &self.viewer.org).await else {
            return false;
        };
        self.viewer.admin = !limited(&user, &access);
        self.viewer.modules = modules;
        true
    }
}

fn frames(
    s: AppState,
    headers: HeaderMap,
    viewer: Viewer,
    rx: broadcast::Receiver<Arc<LiveEvent>>,
    slot: StreamSlot,
    ready: Event,
) -> impl Stream<Item = Result<Event, Infallible>> {
    let mut recheck = tokio::time::interval(RECHECK);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let state = StreamState {
        s,
        headers,
        viewer,
        rx,
        _slot: slot,
        first: Some(ready),
        recheck,
    };
    futures::stream::unfold(state, |mut st| async move {
        if let Some(first) = st.first.take() {
            // The first tick of an interval fires at once: use it up now.
            st.recheck.tick().await;
            return Some((Ok(first), st));
        }
        loop {
            tokio::select! {
                got = st.rx.recv() => match got {
                    Ok(ev) => {
                        if ev.name == LOOK_AGAIN {
                            if st.viewer.concerned(&ev) && !st.may_go_on().await {
                                return None;
                            }
                            continue;
                        }
                        if let Some(frame) = st.viewer.frame(&ev) {
                            return Some((Ok(frame), st));
                        }
                    }
                    // Too slow: some events were skipped, so the page reloads what it shows.
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let frame = Event::default().event("resync").data("{}");
                        return Some((Ok(frame), st));
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                },
                _ = st.recheck.tick() => {
                    if !st.may_go_on().await {
                        return None;
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audiences() {
        assert!(Audience::everyone().includes("a@x.io", false));
        assert!(!Audience::admins().includes("a@x.io", false));
        assert!(Audience::admins().includes("a@x.io", true));
        let p = Audience::people(["a@x.io"]);
        assert!(p.includes("a@x.io", false) && p.includes("b@x.io", true));
        assert!(!p.includes("b@x.io", false));
        assert_eq!(Audience::from_json(&p.json()), p);
    }

    #[test]
    fn viewers_get_only_their_events() {
        let user = User {
            email: "a@x.io".into(),
            name: "A".into(),
            admin: false,
        };
        let v = Viewer {
            org: "acme".into(),
            user,
            admin: false,
            modules: None,
        };
        let ev = |org: &str, audience: Audience| LiveEvent {
            org: org.into(),
            name: "record".into(),
            data: json!({ "id": "1" }),
            audience,
        };
        assert!(v.frame(&ev("acme", Audience::everyone())).is_some());
        assert!(v.frame(&ev("other", Audience::everyone())).is_none());
        assert!(v.frame(&ev("acme", Audience::admins())).is_none());
        assert!(v.frame(&ev("acme", Audience::people(["a@x.io"]))).is_some());
        // Only the records of their pages.
        let pages = |m: &str| Viewer {
            org: "acme".into(),
            user: v.user.clone(),
            admin: false,
            modules: Some(vec![m.into()]),
        };
        let mut deal = ev("acme", Audience::everyone());
        deal.data = json!({ "module": "deals" });
        assert!(pages("deals").frame(&deal).is_some());
        assert!(pages("people").frame(&deal).is_none());
        deal.name = "crm.call".into();
        assert!(pages("deals").frame(&deal).is_none());
    }

    #[tokio::test]
    async fn caps_streams_per_person() {
        let client = mongodb::Client::with_uri_str("mongodb://127.0.0.1:1/")
            .await
            .unwrap();
        let live = Live::new(&client.database("unused"), "crm");
        let slots: Vec<StreamSlot> = (0..MAX_STREAMS)
            .map(|_| live.open("acme|a@x.io".into()).unwrap())
            .collect();
        assert!(live.open("acme|a@x.io".into()).is_none());
        assert!(live.open("acme|b@x.io".into()).is_some());
        drop(slots);
        assert!(live.open("acme|a@x.io".into()).is_some());
    }
}
