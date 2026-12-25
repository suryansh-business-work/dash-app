//! The promise to resolve: by when a ticket has to be finished, by its priority. A priority can have no promise at
//! all. The time counts from when the ticket was opened, also while it waits for the customer, and a reopened ticket
//! keeps the promise it had.

use crate::rules::{self, Settings, day_at, first_reply_due, iso, parse_ms, sla_state, text};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::records::RecordView;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The longest time a ticket may be promised in: 90 days.
const LONGEST: f64 = 2160.0;
pub const LONGEST_MS: i64 = 2160 * rules::HOUR_MS;

/// What the Settings page keeps about promises (the `promises` field of the `settings` record).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Promises {
    /// Hours to resolve, by priority.
    pub urgent: f64,
    pub high: f64,
    pub medium: f64,
    pub low: f64,
    /// Priorities without any promise: neither a first reply nor a resolution is due.
    pub off: Vec<String>,
    /// The team hears when a ticket is close to a promised time or past it (`overdue.rs`).
    pub warnings: bool,
    /// A ticket past a promised time is escalated once by itself.
    pub escalate: bool,
}

impl Default for Promises {
    fn default() -> Self {
        Self {
            urgent: 8.0,
            high: 24.0,
            medium: 72.0,
            low: 168.0,
            off: Vec::new(),
            warnings: true,
            escalate: true,
        }
    }
}

impl Promises {
    pub fn read(kept: Option<&str>) -> Self {
        kept.and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default()
    }

    /// Hours to resolve a ticket of `priority`; none when it has no promise.
    pub fn hours(&self, priority: &str) -> Option<f64> {
        let h = match priority {
            "urgent" => self.urgent,
            "high" => self.high,
            "low" => self.low,
            _ => self.medium,
        };
        self.on(priority).then_some(h)
    }

    fn on(&self, priority: &str) -> bool {
        !self.off.iter().any(|p| p == priority)
    }
}

/// What the Settings page sends of it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PromisesInput {
    pub resolve_urgent_hours: Option<f64>,
    pub resolve_high_hours: Option<f64>,
    pub resolve_medium_hours: Option<f64>,
    pub resolve_low_hours: Option<f64>,
    pub sla_off: Option<Vec<String>>,
    pub sla_warnings: Option<bool>,
    pub sla_escalate: Option<bool>,
}

/// `p` with what the page changed.
pub fn apply(p: &mut Promises, input: &PromisesInput, errors: &mut FieldErrors) {
    for (key, raw, slot) in [
        (
            "resolveUrgentHours",
            input.resolve_urgent_hours,
            &mut p.urgent,
        ),
        ("resolveHighHours", input.resolve_high_hours, &mut p.high),
        (
            "resolveMediumHours",
            input.resolve_medium_hours,
            &mut p.medium,
        ),
        ("resolveLowHours", input.resolve_low_hours, &mut p.low),
    ] {
        match raw {
            None => {}
            Some(h) if h > 0.0 && h <= LONGEST => *slot = h,
            Some(_) => {
                errors.insert(key.into(), "Use more than 0 and at most 2160 hours".into());
            }
        }
    }
    if let Some(off) = &input.sla_off {
        p.off = rules::PRIORITIES
            .iter()
            .filter(|x| off.iter().any(|o| o == *x))
            .map(|x| (*x).to_owned())
            .collect();
    }
    if let Some(b) = input.sla_warnings {
        p.warnings = b;
    }
    if let Some(b) = input.sla_escalate {
        p.escalate = b;
    }
}

/// The fields of a ticket opened at `opened` that its priority decides: when it has to be resolved and, while nobody
/// `replied`, when the first reply is due.
pub fn dues(s: &Settings, priority: &str, opened: i64, replied: bool) -> Map<String, Value> {
    let at = |hours: f64| first_reply_due(opened, hours);
    let resolve = s.promises.hours(priority).map(|h| iso(at(h)));
    let mut set = Map::new();
    set.insert("resolveDue".into(), json!(resolve));
    if !replied {
        let first = s.promises.on(priority).then(|| at(s.sla.hours(priority)));
        set.insert("firstResponseDue".into(), json!(first.map(iso)));
        let day = first.map(|f| day_at(f, s.utc_offset_minutes));
        set.insert("dueBy".into(), json!(day));
    }
    set
}

fn moment(ticket: &RecordView, key: &str) -> Option<i64> {
    text(&ticket.values, key).and_then(|d| parse_ms(&d))
}

/// Where a ticket stands against its promise to resolve, in the words of [`sla_state`].
pub fn resolution(ticket: &RecordView, now: i64) -> &'static str {
    sla_state(
        parse_ms(&ticket.created_at),
        moment(ticket, "resolveDue"),
        moment(ticket, "resolvedAt"),
        now,
    )
}

/// The name of [`resolution`] as a column of the tickets table, which no ticket keeps.
pub const COLUMN: &str = "resolution";

/// [`resolution`] worked out by MongoDB.
fn state(now: i64) -> Document {
    let date = |key: &str| {
        doc! { "$convert": { "input": format!("$values.{key}"), "to": "date", "onError": Bson::Null, "onNull": Bson::Null } }
    };
    let now = DateTime::from_millis(now);
    doc! { "$let": {
        "vars": { "due": date("resolveDue"), "done": date("resolvedAt") },
        "in": { "$switch": {
            "branches": [
                { "case": { "$eq": ["$$due", Bson::Null] }, "then": "none" },
                { "case": { "$ne": ["$$done", Bson::Null] }, "then": { "$cond": [{ "$lte": ["$$done", "$$due"] }, "met", "late"] } },
                { "case": { "$lte": ["$$due", now] }, "then": "overdue" },
                { "case": { "$lte": [
                    { "$subtract": ["$$due", now] },
                    { "$divide": [{ "$subtract": ["$$due", "$createdAt"] }, 4] },
                ] }, "then": "due-soon" },
            ],
            "default": "on-track",
        } },
    } }
}

/// The tickets whose [`resolution`] is one of `states`.
pub fn is_one_of(states: &[&str], now: i64) -> Document {
    doc! { "$expr": { "$in": [state(now), states] } }
}
