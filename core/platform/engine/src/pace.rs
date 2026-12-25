//! How fast this portal answers and how often it fails, for the server history of the Tech portal. Every request to the
//! API and `/mcp` is counted once: how many, how many ended in an error of the server (500 and above), and how long
//! each took until its answer began, in steps, so that a highest-of-95% can be read from sums. Nothing of the request
//! itself is kept: no address, no caller. Every five minutes the sums go to Tech as `<portal>.pace.snapshot`.

use crate::events::{Envelope, OUTBOX};
use crate::http::AppState;
use crate::records::Records;
use axum::extract::{Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::middleware::Next;
use axum::response::Response;
use mongodb::bson::{DateTime, Document};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What Tech hears: `<portal>.pace.snapshot`.
pub const TOLD: &str = "pace.snapshot";
/// The organization the sums travel under: they are the platform's, not a customer's.
pub const PLATFORM: &str = "platform";
pub const EVERY: Duration = Duration::from_secs(300);
/// Up to how many milliseconds an answer of each step took; what took longer is in the step after the last.
pub const STEPS: [u64; 12] = [
    5, 10, 25, 50, 100, 200, 300, 500, 1_000, 2_000, 5_000, 10_000,
];

/// The sums of some requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sums {
    pub requests: u64,
    pub failed: u64,
    /// All answer times together, and the longest.
    pub ms: u64,
    pub longest: u64,
    /// How many answers fell in each of [`STEPS`], and after them.
    pub steps: [u64; STEPS.len() + 1],
}

impl Sums {
    pub fn count(&mut self, ms: u64, failed: bool) {
        self.requests += 1;
        self.failed += u64::from(failed);
        self.ms += ms;
        self.longest = self.longest.max(ms);
        let step = STEPS
            .iter()
            .position(|most| ms <= *most)
            .unwrap_or(STEPS.len());
        if let Some(n) = self.steps.get_mut(step) {
            *n += 1;
        }
    }

    pub fn add(&mut self, more: &Self) {
        self.requests += more.requests;
        self.failed += more.failed;
        self.ms += more.ms;
        self.longest = self.longest.max(more.longest);
        for (n, m) in self.steps.iter_mut().zip(more.steps) {
            *n += m;
        }
    }

    pub fn average(&self) -> u64 {
        self.ms.checked_div(self.requests).unwrap_or(0)
    }

    /// The time within which `percent` of the answers came: the end of the step they are in, never above the longest.
    pub fn within(&self, percent: u64) -> u64 {
        let wanted = (self.requests * percent).div_ceil(100);
        let mut seen = 0;
        for (n, most) in self.steps.iter().zip(STEPS) {
            seen += n;
            if seen >= wanted {
                return most.min(self.longest);
            }
        }
        self.longest
    }
}

/// What was counted since Tech was last told.
#[derive(Debug, Default)]
pub struct Pace(Mutex<Sums>);

impl Pace {
    fn count(&self, ms: u64, failed: bool) {
        let mut sums = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sums.count(ms, failed);
    }

    fn take(&self) -> Sums {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn counts(path: &str) -> bool {
    (path.starts_with("/api/") || path.starts_with("/mcp")) && path != "/api/health"
}

pub(crate) async fn measure(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !counts(req.uri().path()) {
        return next.run(req).await;
    }
    let began = Instant::now();
    let res = next.run(req).await;
    let open = res.headers().get(CONTENT_TYPE);
    // A line that stays open is not an answer with a time.
    if !open.is_some_and(|t| t.as_bytes().starts_with(b"text/event-stream")) {
        let ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        state.records.pace.count(ms, res.status().is_server_error());
    }
    res
}

/// Tells Tech what was counted since the last time; nothing when nobody asked anything.
pub(crate) async fn tell(records: &Records) -> mongodb::error::Result<()> {
    let sums = records.pace.take();
    if sums.requests == 0 || !records.events {
        return Ok(());
    }
    let me = &records.def.id;
    let data = json!({ "at": DateTime::now().timestamp_millis(), "sums": sums });
    let ev = Envelope::new(&format!("{me}.{TOLD}"), me, PLATFORM, PLATFORM, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

pub(crate) async fn run(records: Records) {
    let mut every = tokio::time::interval(EVERY);
    loop {
        every.tick().await;
        if let Err(e) = tell(&records).await {
            tracing::warn!(error = %e, "telling how fast this portal answers failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_know_the_usual_the_slow_and_the_slowest() {
        let mut s = Sums::default();
        assert_eq!((s.average(), s.within(95)), (0, 0));
        for _ in 0..95 {
            s.count(8, false);
        }
        for _ in 0..4 {
            s.count(400, true);
        }
        assert_eq!((s.within(50), s.within(95), s.within(99)), (10, 10, 400));
        let mut late = Sums::default();
        late.count(60_000, false);
        s.add(&late);
        assert_eq!((s.requests, s.failed, s.longest), (100, 4, 60_000));
        assert_eq!((s.within(100), s.steps[STEPS.len()]), (60_000, 1));
        assert_eq!(s.average(), (95 * 8 + 4 * 400 + 60_000) / 100);
    }

    #[test]
    fn only_the_api_is_counted() {
        assert!(counts("/api/o/acme/summary") && counts("/mcp"));
        assert!(!counts("/api/health") && !counts("/assets/index.js") && !counts("/"));
    }

    #[tokio::test]
    async fn tech_hears_the_sums_once() {
        use crate::testing::{Harness, org_event, sso};
        use axum::http::Method;
        let h = Harness::new(crate::testdata::SAMPLE, true, true).await;
        h.send(org_event("acme", 1, "Acme")).await;
        for path in ["/api/me", "/api/me", "/api/nowhere", "/api/health"] {
            h.call(Method::GET, path, None, Some(&sso("max@acme.com", false)))
                .await;
        }
        tell(&h.records).await.unwrap();
        tell(&h.records).await.unwrap();
        let kind = format!("{}.{TOLD}", h.records.def.id);
        let outbox = h.records.db.collection::<Document>(OUTBOX);
        let told = outbox.find_one(mongodb::bson::doc! { "routingKey": &kind });
        let told = told.await.unwrap().unwrap();
        let ev: Envelope = serde_json::from_str(told.get_str("body").unwrap()).unwrap();
        let sums: Sums = serde_json::from_value(ev.data["sums"].clone()).unwrap();
        assert_eq!((sums.requests, sums.failed), (3, 0));
        assert_eq!(h.told(&kind).await.len(), 1);
        h.drop().await;
    }
}
