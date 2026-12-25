//! The open page of a visitor hears at once that their chat changed: `POST /api/public/o/<org>/support/chats/live`, a
//! server-sent event stream. The key goes in the body like in every other call of `visitor_chat.rs`, never in the
//! address, so the page reads it with `fetch` and not with an `EventSource`.
//!
//! The stream listens to the live events of this server and lets through only those of the chat the key opens. It never
//! says what changed: the page gets an empty `changed` and asks `chats/look`, which decides what a visitor may read.
//! A page without the stream asks every few seconds, so nothing depends on it.

use crate::help;
use crate::routes::{live, settings};
use crate::visitor_chat::{self, KeyInput};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures::Stream;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::live::LiveEvent;
use portal_engine::records::Records;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio::time::{Interval, MissedTickBehavior, interval};

/// Says that an agent types; it reaches these streams only, no colleague's page.
pub const TYPING: &str = "chat-agent-typing";
/// Pages that may listen to one chat, and all visitors together on one server.
const EACH: usize = 4;
const ALL: usize = 2_000;
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// How often an open stream checks that its key still opens the chat.
const RECHECK: Duration = Duration::from_secs(30);

/// The open streams of each chat.
static OPEN: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Mutex::default);

fn slots() -> MutexGuard<'static, HashMap<String, usize>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One open stream, counted until dropped.
struct Slot(String);

impl Slot {
    fn take(chat: &str) -> Option<Self> {
        let mut open = slots();
        let all: usize = open.values().sum();
        if all >= ALL || open.get(chat).is_some_and(|n| *n >= EACH) {
            return None;
        }
        *open.entry(chat.to_owned()).or_insert(0) += 1;
        Some(Self(chat.to_owned()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut open = slots();
        if let Some(n) = open.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.0);
            }
        }
    }
}

/// Is this event about the visitor's own chat? Everything else stays here.
fn is_about(ev: &LiveEvent, org: &str, chat: &str) -> bool {
    let named = |key: &str| ev.data[key].as_str() == Some(chat);
    ev.org == org
        && match ev.name.as_str() {
            "record" => ev.data["module"] == "chats" && named("id"),
            name => name.strip_prefix("support.") == Some(TYPING) && named("chat"),
        }
}

struct Listener {
    records: Records,
    org: String,
    chat: String,
    key: String,
    rx: Receiver<Arc<LiveEvent>>,
    recheck: Interval,
    ready: bool,
    _slot: Slot,
}

impl Listener {
    /// Does the organization still offer chats, and does the key still open this one?
    async fn may_go_on(&self) -> ApiResult<bool> {
        let (records, org) = (&self.records, self.org.as_str());
        let s = settings(records, org).await?;
        let offered =
            s.public_help && s.offers("chat") && help::running(records, org).await?.is_some();
        Ok(offered
            && visitor_chat::is_open(records, org, &self.key).await?
            && live(records, org, "chats", &self.chat).await.is_ok())
    }

    /// Waits for news of the chat; false when the stream is over.
    async fn next(&mut self) -> bool {
        if !self.ready {
            self.ready = true;
            // The first tick of an interval comes at once.
            self.recheck.tick().await;
            return true;
        }
        loop {
            tokio::select! {
                got = self.rx.recv() => match got {
                    Ok(ev) if !is_about(&ev, &self.org, &self.chat) => {}
                    // Too slow, so some were skipped: the page looks to be sure.
                    Ok(_) | Err(RecvError::Lagged(_)) => return true,
                    Err(RecvError::Closed) => return false,
                },
                _ = self.recheck.tick() => {
                    if !self.may_go_on().await.unwrap_or(false) {
                        return false;
                    }
                }
            }
        }
    }
}

fn frames(listener: Listener) -> impl Stream<Item = Result<Event, Infallible>> {
    futures::stream::unfold(listener, |mut l| async move {
        let changed = Event::default().event("changed").data("{}");
        l.next().await.then_some((Ok(changed), l))
    })
}

pub async fn listen(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Response> {
    // Listens first, so nothing falls between the check and the first look.
    let rx = state.records.live().subscribe();
    let (chat, _, _) = visitor_chat::opened(&state, &headers, &org, &input.key).await?;
    let slot = Slot::take(&chat.id).ok_or_else(|| {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "This chat is open on too many pages.",
        )
    })?;
    let mut recheck = interval(RECHECK);
    recheck.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let listener = Listener {
        records: state.records.clone(),
        org,
        chat: chat.id,
        key: input.key,
        rx,
        recheck,
        ready: false,
        _slot: slot,
    };
    let mut res = Sse::new(frames(listener))
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response();
    res.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use portal_engine::live::Audience;
    use serde_json::{Value, json};

    #[test]
    fn a_visitor_hears_only_of_their_own_chat() {
        let ev = |org: &str, name: &str, data: Value| LiveEvent {
            org: org.into(),
            name: name.into(),
            data,
            audience: Audience::everyone(),
        };
        let mine =
            |org: &str, name: &str, data: Value| is_about(&ev(org, name, data), "acme", "c1");
        let typing = "support.chat-agent-typing";
        assert!(mine(
            "acme",
            "record",
            json!({ "module": "chats", "id": "c1" })
        ));
        assert!(mine("acme", typing, json!({ "chat": "c1" })));
        // Another organization, another chat, another kind of record with the same id, and what is not for visitors.
        assert!(!mine(
            "other",
            "record",
            json!({ "module": "chats", "id": "c1" })
        ));
        assert!(!mine("other", typing, json!({ "chat": "c1" })));
        assert!(!mine(
            "acme",
            "record",
            json!({ "module": "chats", "id": "c2" })
        ));
        assert!(!mine(
            "acme",
            "record",
            json!({ "module": "tickets", "id": "c1" })
        ));
        assert!(!mine("acme", typing, json!({ "chat": "c2" })));
        assert!(!mine(
            "acme",
            "support.chat-typing",
            json!({ "chat": "c1" })
        ));
        assert!(!mine("acme", "support.assigned", json!({ "ticket": "c1" })));
        assert!(!mine("acme", "job", json!({})));
    }

    #[test]
    fn one_chat_has_only_a_few_streams() {
        let mut held: Vec<Slot> = (0..EACH).map(|_| Slot::take("slots-a").unwrap()).collect();
        assert!(Slot::take("slots-a").is_none());
        assert!(Slot::take("slots-b").is_some());
        held.pop();
        assert!(Slot::take("slots-a").is_some());
        drop(held);
        assert!(!slots().contains_key("slots-a"));
    }
}
