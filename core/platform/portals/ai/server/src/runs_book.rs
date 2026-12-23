//! The "Book a meeting" step of a WhatsApp flow. The Bookings portal keeps the services, hours and bookings, so the
//! step asks it by event and waits for its answer (`ai.booking-asks.created`, answered by
//! `bookings.booking-answers.created`):
//!
//! 1. it asks for the free times of the service the step names, and sends them to the contact as a numbered list;
//! 2. it waits for the contact to answer with a number;
//! 3. it asks Bookings to book that time with the contact's name, number and email, by the rules of the booking page.
//!
//! The step leaves through `booked` (with `booking.when` and `booking.id`), `none` (no free time) or `failed` (with
//! `booking.error`): a refusal of Bookings, a reply that is not one of the numbers, no reply in time, or Bookings not
//! answering within two minutes.

use super::{Desk, LEASE, State, WINDOW_MS, states};
use crate::desk::{obj, refuse};
use crate::flows::{Graph, Node, Step, render_vars};
use crate::util::{now_ms, num, text_or};
use mongodb::bson::doc;
use mongodb::options::ReturnDocument;
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const ASK: &str = "ai.booking-asks.created";
pub const ANSWER: &str = "bookings.booking-answers.created";
/// How long Bookings has to answer.
const ASK_WAIT: i64 = 2 * 60_000;
const INTRO: &str = "Reply with the number of the time that suits you:";

type Vars = HashMap<String, String>;

/// The phase a run waiting in this step is in, as kept in its state.
pub const SLOTS: &str = "slots";
pub const CHOOSE: &str = "choose";
pub const BOOK: &str = "book";

/// Bookings answered an ask: the run that waits for it goes on.
pub async fn answered(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let ask = ev.data["ask"].as_str().unwrap_or_default();
    if ask.is_empty() {
        return Ok(());
    }
    let found = states(records)
        .find_one_and_update(
            doc! { "org": &ev.org_id, "asked": ask },
            doc! { "$set": { "due": now_ms() + LEASE, "asked": "" } },
        )
        .return_document(ReturnDocument::After)
        .await?;
    let Some(state) = found else { return Ok(()) };
    let desk = Desk::background(
        records,
        [&state.org, &state.person, &state.business, &state.id],
    );
    desk.booking_answer(state, &ev.data).await
}

/// The free times as the contact reads them: one per line, numbered from 1.
pub fn numbered(slots: &[Value]) -> String {
    slots
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}. {}", i + 1, s["label"].as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The time the contact picked by its number, if the reply is one of them.
pub fn picked<'a>(slots: &'a [Value], reply: &str) -> Option<&'a Value> {
    let n: usize = reply.trim().trim_end_matches('.').parse().ok()?;
    slots.get(n.checked_sub(1)?)
}

fn whole(c: &serde_json::Map<String, Value>, key: &str, default: f64) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    let n = num(c, key).unwrap_or(default) as i64;
    n
}

impl Desk {
    /// Asks Bookings and keeps the run until the answer comes, or for two minutes.
    pub(super) async fn ask_bookings(
        &self,
        s: &mut State,
        node: &Node,
        vars: &Vars,
        kind: &str,
        more: Value,
    ) -> ApiResult<()> {
        let c = &node.config;
        let ask = crate::assistant::new_id();
        let mut data = json!({
            "ask": ask, "run": s.id, "kind": kind, "service": render_vars(&text_or(c, "service"), vars),
            "days": whole(c, "days", 7.0), "count": whole(c, "count", 5.0),
        });
        if let (Some(d), Value::Object(m)) = (data.as_object_mut(), more) {
            d.extend(m);
        }
        if self.records.events {
            let ev = Envelope::new(ASK, "ai", &s.org, &s.person, 0, data);
            let outbox = self
                .records
                .db
                .collection::<mongodb::bson::Document>(OUTBOX);
            outbox.insert_one(ev.outbox_doc()).await?;
            self.records.outbox_ready.notify_one();
        }
        s.phase = kind.to_owned();
        s.asked = ask;
        s.replying = false;
        s.vars = json!(vars).to_string();
        if !self.keep_run(s, now_ms() + ASK_WAIT).await? {
            return Ok(());
        }
        let so_far = json!({ "status": "waiting-booking", "steps": s.steps.len(), "transcript": json!(s.steps).to_string() });
        self.note_run(obj(so_far)).await.map(|_| ())
    }

    /// Leaves the step through `exit`, and walks on.
    pub(super) async fn leave_booking(
        &self,
        mut s: State,
        graph: &Graph,
        exit: &str,
        note: String,
        vars: &Vars,
    ) -> ApiResult<()> {
        s.phase.clear();
        s.asked.clear();
        s.replying = false;
        s.vars = json!(vars).to_string();
        let Some(node) = graph.node(&s.node) else {
            return self
                .end_run(&s, "failed", Some("A step of the flow is missing."))
                .await;
        };
        s.steps.push(Step {
            at: crate::desk::now_iso(),
            ..Step::new(node, Some(exit.to_owned()), note)
        });
        let Some(next) = graph.next(&node.id, exit) else {
            return self.end_run(&s, "completed", None).await;
        };
        s.node.clone_from(&next.id);
        Box::pin(self.go_on(s)).await
    }

    /// The run waited in this step and its time is over.
    pub(super) async fn booking_timed_out(
        &self,
        s: State,
        graph: &Graph,
        mut vars: Vars,
    ) -> ApiResult<()> {
        let why = if s.phase == CHOOSE {
            "No reply in time"
        } else {
            "Bookings did not answer in time"
        };
        vars.insert("booking.error".into(), why.into());
        self.leave_booking(s, graph, "failed", why.into(), &vars)
            .await
    }

    /// What Bookings answered: the free times to offer, or the booking.
    async fn booking_answer(&self, mut s: State, data: &Value) -> ApiResult<()> {
        let graph = Graph::parse(&s.graph).map_err(refuse)?;
        let mut vars: Vars = serde_json::from_str(&s.vars).unwrap_or_default();
        let error = data["error"].as_str().unwrap_or_default();
        if !error.is_empty() {
            vars.insert("booking.error".into(), error.into());
            return self
                .leave_booking(s, &graph, "failed", format!("Bookings: {error}"), &vars)
                .await;
        }
        if s.phase == BOOK {
            let when = data["when"].as_str().unwrap_or_default();
            vars.insert("booking.when".into(), when.into());
            vars.insert(
                "booking.id".into(),
                data["booking"].as_str().unwrap_or_default().into(),
            );
            return self
                .leave_booking(s, &graph, "booked", format!("Booked {when}"), &vars)
                .await;
        }
        let slots = data["slots"].as_array().cloned().unwrap_or_default();
        let Some(node) = graph.node(&s.node).cloned() else {
            return self
                .end_run(&s, "failed", Some("A step of the flow is missing."))
                .await;
        };
        if slots.is_empty() {
            let note = format!(
                "No free time of {}",
                data["service"].as_str().unwrap_or_default()
            );
            return self.leave_booking(s, &graph, "none", note, &vars).await;
        }
        if now_ms() - s.heard > WINDOW_MS {
            let why = "WhatsApp lets you write freely only within 24 hours of the contact's last message.";
            vars.insert("booking.error".into(), why.into());
            return self
                .leave_booking(s, &graph, "failed", why.into(), &vars)
                .await;
        }
        let list = numbered(&slots);
        vars.insert("booking.slots".into(), json!(slots).to_string());
        vars.insert("booking.times".into(), list.clone());
        let intro = render_vars(&text_or(&node.config, "intro"), &vars);
        let intro = if intro.trim().is_empty() {
            INTRO.to_owned()
        } else {
            intro
        };
        let body = format!("{}\n{list}", intro.trim());
        let to = vars.get("contact.phone").cloned().unwrap_or_default();
        self.queue_chat(&s, &to, &body, None).await?;
        let hours = num(&node.config, "timeoutHours")
            .unwrap_or(24.0)
            .clamp(1.0, crate::flows::MAX_WAIT_HOURS);
        s.phase = CHOOSE.into();
        s.replying = true;
        s.vars = json!(vars).to_string();
        #[allow(clippy::cast_possible_truncation)]
        let due = now_ms() + (hours * 3_600_000.0) as i64;
        if !self.keep_run(&mut s, due).await? {
            return Ok(());
        }
        let so_far = json!({ "status": "waiting-reply", "steps": s.steps.len(), "transcript": json!(s.steps).to_string() });
        self.note_run(obj(so_far)).await.map(|_| ())
    }

    /// The contact answered the list of times.
    pub(super) async fn chose(&self, mut s: State, text: &str, at: i64) -> ApiResult<()> {
        let graph = Graph::parse(&s.graph).map_err(refuse)?;
        let mut vars: Vars = serde_json::from_str(&s.vars).unwrap_or_default();
        for name in ["reply", "message"] {
            vars.insert(name.into(), text.to_owned());
        }
        s.heard = at;
        let slots: Vec<Value> = vars
            .get("booking.slots")
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default();
        let Some(slot) = picked(&slots, text).cloned() else {
            let why = "The reply was not one of the numbers offered";
            vars.insert("booking.error".into(), why.into());
            return self
                .leave_booking(s, &graph, "failed", format!("{why}: {text}"), &vars)
                .await;
        };
        let Some(node) = graph.node(&s.node).cloned() else {
            return self
                .end_run(&s, "failed", Some("A step of the flow is missing."))
                .await;
        };
        let email = text_or(&node.config, "email");
        let email = if email.is_empty() {
            "{{ contact.email }}".to_owned()
        } else {
            email
        };
        let more = json!({
            "start": slot["start"], "name": vars.get("contact.name").cloned().unwrap_or_default(),
            "phone": vars.get("contact.phone").cloned().unwrap_or_default(), "email": render_vars(&email, &vars).trim(),
        });
        self.ask_bookings(&mut s, &node, &vars, BOOK, more).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_numbered_and_picked_by_number() {
        let slots = vec![
            json!({ "label": "Mon 4 Jan, 09:30" }),
            json!({ "label": "Tue 5 Jan, 10:00" }),
        ];
        assert_eq!(numbered(&slots), "1. Mon 4 Jan, 09:30\n2. Tue 5 Jan, 10:00");
        assert_eq!(picked(&slots, " 2. ").unwrap()["label"], "Tue 5 Jan, 10:00");
        for wrong in ["0", "3", "two", ""] {
            assert!(picked(&slots, wrong).is_none(), "{wrong}");
        }
    }
}
