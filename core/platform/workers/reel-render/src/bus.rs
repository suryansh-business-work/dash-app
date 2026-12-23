//! The renderer on the event bus: it hears `marketing.reel-exports.created` and tells `reel-render.exports.updated`,
//! which Marketing applies to the job as a renderer's report.

use crate::platform::NAME;
use crate::render::{Renderer, Tell, Update};
use portal_engine::events::Envelope;
use portal_engine::extension::BoxFuture;
use portal_engine::workers::{Publisher, Worker};
use serde_json::json;

pub const HEARS: &str = "marketing.reel-exports.created";
pub const TELLS: &str = "reel-render.exports.updated";

pub struct Bus {
    pub renderer: Renderer,
}

/// Tells Marketing over the bus, one step further than the event it answers.
struct Over<'a> {
    out: &'a Publisher,
    actor: &'a str,
    hops: u32,
}

/// The event an update travels in.
pub fn envelope(org: &str, actor: &str, hops: u32, u: &Update) -> Envelope {
    Envelope::new(TELLS, NAME, org, actor, hops, json!(u))
}

impl Tell for Over<'_> {
    fn tell<'a>(&'a self, org: &'a str, u: Update) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.out
                .send(&envelope(org, self.actor, self.hops, &u))
                .await
        })
    }
}

impl Worker for Bus {
    fn on_event<'a>(
        &'a self,
        ev: Envelope,
        out: &'a Publisher,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let id = ev.data["id"].as_str().unwrap_or_default();
            if ev.kind != HEARS || id.is_empty() || ev.org_id.is_empty() {
                return Ok(());
            }
            let over = Over {
                out,
                actor: &ev.actor,
                hops: ev.hops + 1,
            };
            self.renderer.handle(&ev.org_id, id, &ev.actor, &over).await
        })
    }
}
