//! Incoming calls: which of the organization's numbers was called, what it is for, and who takes the call. No
//! telephony runs here. Integrations tells the portal that a call rings (`integrations.inbound-calls.created`, with
//! `from`, `to`, `reference`, `provider` and perhaps `contact`), and this module writes the call, picks the agent from
//! the routing rules and leaves a line in the call's timeline. A carrier that rings the portal is a provider hook of
//! Integrations: this side only holds the numbers (`call-numbers`) and the rules (`call-routes`).

use crate::routes;
use crate::rules::{self, text};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, json};

pub const EVENT: &str = "integrations.inbound-calls.created";
const SOURCE: &str = "integrations.inbound-calls";

/// The last digits two numbers are compared by, so +91 98765 43210 and 098765-43210 are one number.
const TAIL: usize = 10;

fn tail(number: &str) -> String {
    let digits: Vec<char> = number.chars().filter(char::is_ascii_digit).collect();
    digits[digits.len().saturating_sub(TAIL)..].iter().collect()
}

/// Two numbers are the same when their last ten digits are (and they have at least seven).
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (tail(a), tail(b));
    a.len() >= 7 && a == b
}

/// Names from a list written as lines or with commas.
pub fn names(list: &str) -> Vec<String> {
    list.split([',', ';', '\n'])
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .collect()
}

/// Where an incoming call goes.
#[derive(Debug, PartialEq)]
pub struct Routing {
    /// What the called number is for ("support", "sales" …), as the organization named it.
    pub purpose: String,
    pub route: Option<(String, String)>,
    pub agent: Option<String>,
    /// One line for the timeline.
    pub why: String,
}

async fn active(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "values.active": { "$ne": false } };
    let mut rows = records
        .coll(module)
        .find(filter)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .limit(500)
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        out.push(RecordView::from_doc(&rows.deserialize_current()?));
    }
    Ok(out)
}

async fn last_call(
    records: &Records,
    org: &str,
    filter: Document,
) -> ApiResult<Option<RecordView>> {
    let mut all = doc! { "orgId": org, "deletedAt": Bson::Null, "values.agent": { "$nin": [Bson::Null, ""] } };
    all.extend(filter);
    let mut rows = records
        .coll("calls")
        .find(all)
        .sort(doc! { "createdAt": -1 })
        .limit(1)
        .await?;
    Ok(if rows.advance().await? {
        Some(RecordView::from_doc(&rows.deserialize_current()?))
    } else {
        None
    })
}

/// Who takes a call to `to` from `from`: the most specific active rule (one for that number before one for any), then
/// its strategy. `fixed` is the first agent, `last-agent` the one who last spoke to this caller, `round-robin` the
/// next of the list after the one who took this rule's last call. When nobody is found the rule's fallback takes it.
pub async fn route(records: &Records, org: &str, to: &str, from: &str) -> ApiResult<Routing> {
    let purpose = active(records, org, "call-numbers")
        .await?
        .iter()
        .find(|n| same(&text(&n.values, "number"), to))
        .map(|n| text(&n.values, "purpose"))
        .unwrap_or_default();
    let rules_of = active(records, org, "call-routes").await?;
    let by = |specific: bool| {
        rules_of.iter().find(|r| {
            let number = text(&r.values, "number");
            if specific {
                same(&number, to)
            } else {
                number.is_empty()
            }
        })
    };
    let Some(rule) = by(true).or_else(|| by(false)) else {
        return Ok(Routing {
            purpose,
            route: None,
            agent: None,
            why: "Incoming call: no routing rule matched".into(),
        });
    };
    let name = text(&rule.values, "name");
    let listed = names(&text(&rule.values, "agents"));
    let fallback = Some(text(&rule.values, "fallback")).filter(|f| !f.is_empty());
    let strategy = text(&rule.values, "strategy");
    let picked = match strategy.as_str() {
        "last-agent" => last_call(
            records,
            org,
            doc! { "values.phone": from, "values.direction": "inbound" },
        )
        .await?
        .map(|c| text(&c.values, "agent")),
        "round-robin" => {
            let last = last_call(records, org, doc! { "values.route": &rule.id })
                .await?
                .map(|c| text(&c.values, "agent"));
            let at = last.and_then(|a| listed.iter().position(|n| *n == a));
            match (at, listed.len()) {
                (_, 0) => None,
                (None, _) => listed.first().cloned(),
                (Some(i), n) => listed.get((i + 1) % n).cloned(),
            }
        }
        _ => listed.first().cloned(),
    };
    let agent = picked.or(fallback).or_else(|| listed.first().cloned());
    let why = match &agent {
        Some(a) => format!("Incoming call routed to {a} by “{name}”"),
        None => format!("Incoming call: “{name}” has nobody to take it"),
    };
    Ok(Routing {
        purpose,
        route: Some((rule.id.clone(), name)),
        agent,
        why,
    })
}

/// Integrations reports a ringing call: once for each carrier reference, the call and its first timeline line.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let values = ev.data["values"].as_object().unwrap_or(&empty);
    let (from, to) = (text(values, "from"), text(values, "to"));
    let reference = text(values, "reference");
    if from.is_empty() || reference.is_empty() {
        return Ok(());
    }
    let source = format!("{SOURCE}:{reference}");
    if records
        .find_by_source(&ev.org_id, "calls", &source)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let routing = route(records, &ev.org_id, &to, &from).await?;
    let contact = Some(text(values, "contact"))
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| from.clone());
    let call = json!({
        "contact": contact, "phone": from, "direction": "inbound", "mode": "portal", "provider": text(values, "provider"),
        "status": "ringing", "startedAt": rules::iso(routes::now_ms()), "fromNumber": to, "reference": reference,
        "agent": routing.agent, "route": routing.route.as_ref().map(|r| r.0.clone()), "purpose": routing.purpose,
    });
    let actor = Actor::person("integrations@communications");
    let made = records
        .create(
            &ev.org_id,
            "calls",
            call.as_object().unwrap_or(&empty),
            Some(source.clone()),
            &actor,
        )
        .await?;
    let line = json!({
        "message": routing.why, "call": made.id, "kind": "control", "level": if routing.agent.is_some() { "info" } else { "warn" },
        "provider": text(values, "provider"),
        "data": json!({ "from": from, "to": to, "purpose": routing.purpose, "route": routing.route.map(|r| r.1) }).to_string(),
    });
    records
        .create(
            &ev.org_id,
            "call-events",
            line.as_object().unwrap_or(&empty),
            Some(format!("{source}:routed")),
            &actor,
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_match_however_they_were_typed() {
        assert!(same("+91 98765 43210", "098765-43210"));
        assert!(!same("+91 98765 43210", "+91 98765 43211"));
        assert!(!same("123", "123"), "too short to tell");
        assert!(!same("", ""));
    }

    #[test]
    fn a_list_of_agents_is_read_from_lines_and_commas() {
        assert_eq!(names("Asha, Ravi\n;Meera ,,"), ["Asha", "Ravi", "Meera"]);
        assert!(names("  ").is_empty());
    }
}
