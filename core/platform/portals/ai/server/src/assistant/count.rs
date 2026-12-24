//! One record per question (`assistant-questions`): who asked, how it ended and what they thought of the answer.
//! Never what was asked or answered. The dashboards of other portals count these records by their events.

use super::MESSAGES;
use super::turn::{Message, THINKING};
use crate::desk::{Desk, obj};
use crate::util::iso;
use portal_engine::error::ApiResult;
use serde_json::{Map, Value, json};

const MODULE: &str = "assistant-questions";

fn values_of(m: &Message) -> Map<String, Value> {
    let rating = match m.rating {
        1 => Some("helpful"),
        -1 => Some("not-helpful"),
        _ => None,
    };
    #[allow(clippy::cast_precision_loss)]
    let seconds = (m.took_ms as f64 / 100.0).round() / 10.0;
    obj(json!({
        "person": m.person, "askedAt": iso(m.asked_at), "status": m.status, "rating": rating,
        "seconds": (m.took_ms > 0).then_some(seconds), "files": m.files.iter().filter(|f| f.kind != super::files::FOUND).count(), "tools": m.tools.len(),
        "tokens": (m.tokens > 0).then_some(m.tokens), "model": (!m.model.is_empty()).then_some(&m.model),
    }))
}

impl Desk {
    /// Writes down how a question ended, or that its rating changed.
    pub async fn count_message(&self, id: &str) -> ApiResult<()> {
        let found = self
            .store::<Message>(MESSAGES)
            .find_one(self.named(id))
            .await?;
        let Some(m) = found.filter(|m| m.status != THINKING) else {
            return Ok(());
        };
        let source = format!("ai.assistant:{}", m.id);
        let values = values_of(&m);
        match self
            .records
            .find_by_source(&self.org, MODULE, &source)
            .await?
        {
            Some(was) => self.patch(MODULE, &was, values).await.map(|_| ()),
            None => self
                .records
                .create(&self.org, MODULE, &values, Some(source), &self.actor())
                .await
                .map(|_| ()),
        }
    }
}
