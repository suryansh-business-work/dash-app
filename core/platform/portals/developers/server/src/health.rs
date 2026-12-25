//! Is everything connected and working? The channels with their last call, the backlog of deliveries, checks of the
//! setup, and the read-only endpoints run from the server, without a key.

use crate::api::{self, Caller, Input};
use crate::catalogue::{self, ENDPOINTS, Endpoint, event_types};
use crate::clients::old_scopes;
use crate::common::{CLIENTS, KEYS, LOGS, REQUESTS, active_org, line, text, today, whole, words};
use crate::logs::{self, Line};
use crate::net::Net;
use crate::records::{self, BY, WRITES};
use crate::{deliveries, hooks, keys, mask};
use futures::StreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::seal;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// The channels of every organization: id, name, and the kinds of the integration log that belong to it.
const CHANNELS: [(&str, &str, &[&str]); 4] = [
    ("mcp", "AI apps (MCP)", &["mcp-tool"]),
    ("email", "Email", &["email"]),
    (
        "messages",
        "Messages",
        &["whatsapp-out", "whatsapp-in", "message", "delivery-receipt"],
    ),
    ("website", "Website forms", &["website-form"]),
];

fn day_ago() -> DateTime {
    DateTime::from_millis(DateTime::now().timestamp_millis() - 86_400_000)
}

/// When something last happened, and calls and failures of the last day.
struct Recent {
    last: Option<String>,
    last_failed: bool,
    error: Option<String>,
    total: u64,
    failed: u64,
}

async fn recent(
    records: &Records,
    module: &str,
    filter: Document,
    failed: Document,
) -> ApiResult<Recent> {
    let rows = records.coll(module);
    let last = rows
        .find_one(filter.clone())
        .sort(doc! { "createdAt": -1 })
        .await?;
    let said = |k: &str| {
        let v = last.as_ref()?.get_document("values").ok()?;
        v.get_str(k).ok().map(str::to_owned)
    };
    let mut day = filter;
    day.insert("createdAt", doc! { "$gte": day_ago() });
    let total = rows.count_documents(day.clone()).await?;
    day.extend(failed);
    let bad = rows.count_documents(day).await?;
    let state = said("status").or_else(|| said("outcome"));
    Ok(Recent {
        last: said("occurredAt"),
        last_failed: state.is_some_and(|s| !["success", "skipped"].contains(&s.as_str())),
        error: said("error"),
        total,
        failed: bad,
    })
}

/// ok, warning (the last call failed) or idle (nothing yet).
fn mood(r: &Recent) -> &'static str {
    match (&r.last, r.last_failed) {
        (None, _) => "idle",
        (_, true) => "warning",
        _ => "ok",
    }
}

fn card(id: &str, kind: &str, name: &str, state: &str, r: &Recent) -> Value {
    json!({
        "id": id, "kind": kind, "name": name, "state": state, "lastAt": r.last,
        "error": if r.last_failed { r.error.clone() } else { None }, "calls24h": r.total, "failed24h": r.failed,
    })
}

/// The state of a record that has `lastSuccessAt` and `lastFailureAt`.
fn own_state(v: &Map<String, Value>) -> &'static str {
    let (good, bad) = (text(v, "lastSuccessAt"), text(v, "lastFailureAt"));
    match text(v, "status") {
        "suspended" | "paused" | "revoked" => "off",
        "failing" => "failing",
        _ if good.is_empty() && bad.is_empty() => "idle",
        _ if bad > good => "warning",
        _ => "ok",
    }
}

fn own_card(kind: &str, r: &RecordView) -> Value {
    let v = &r.values;
    let state = own_state(v);
    let last = text(v, "lastSuccessAt").max(text(v, "lastFailureAt"));
    let error = matches!(state, "warning" | "failing").then(|| text(v, "lastError"));
    json!({
        "id": r.id, "kind": kind, "name": text(v, "name"), "state": state, "error": error,
        "lastAt": Some(last).filter(|l| !l.is_empty()),
    })
}

async fn by_status(
    records: &Records,
    org: &str,
    module: &str,
    without: &str,
) -> ApiResult<Vec<RecordView>> {
    let mut list = records.all(org, module, &Map::new()).await?;
    list.retain(|r| text(&r.values, "status") != without);
    list.sort_by_key(|r| text(&r.values, "name").to_lowercase());
    Ok(list)
}

/// The health page in one answer.
pub async fn overview(records: &Records, org: &str) -> ApiResult<Value> {
    let keys = by_status(records, org, KEYS, "revoked").await?;
    let clients = by_status(records, org, CLIENTS, "revoked").await?;
    let webhooks = hooks::all(records, org).await?;
    let base = doc! { "orgId": org, "deletedAt": Bson::Null };
    let bad = doc! { "values.outcome": { "$ne": "success" } };
    let calls = recent(records, REQUESTS, base.clone(), bad).await?;
    let state = if keys.is_empty() { "off" } else { mood(&calls) };
    let mut channels = vec![card("api", "channel", "API with keys", state, &calls)];
    for (id, name, kinds) in CHANNELS {
        let mut of = base.clone();
        of.insert("values.kind", doc! { "$in": kinds });
        let r = recent(records, LOGS, of, doc! { "values.status": "failed" }).await?;
        channels.push(card(id, "channel", name, mood(&r), &r));
    }
    Ok(json!({
        "channels": channels,
        "clients": clients.iter().map(|c| own_card("client", c)).collect::<Vec<_>>(),
        "webhooks": webhooks.iter().map(|h| own_card("webhook", h)).collect::<Vec<_>>(),
        "backlog": deliveries::backlog(records, org).await?,
    }))
}

// ---- Setup checks ----

/// A check with its result: pass, warn or fail; `section` is where to put it right.
fn check(group: &str, name: &str, result: &str, detail: impl Into<String>, section: &str) -> Value {
    json!({ "group": group, "name": name, "result": result, "detail": detail.into(), "section": section })
}

/// `lapsed`: the keys whose access to records ended with the person who gave it.
fn key_checks(keys: &[RecordView], lapsed: &HashSet<String>, today: &str, out: &mut Vec<Value>) {
    let (g, s) = ("API keys", "api-keys");
    if keys.is_empty() {
        out.push(check(
            g,
            "A working key",
            "warn",
            "There is no working key, so no app can call the API.",
            s,
        ));
        return;
    }
    out.push(check(
        g,
        "A working key",
        "pass",
        format!("{} in use.", keys.len()),
        s,
    ));
    let soon = add_days(today, 14);
    for k in keys {
        let v = &k.values;
        let (name, ends) = (text(v, "name"), text(v, "expiresOn"));
        let old = old_scopes(v);
        if keys::refusal(v, today).is_some() {
            out.push(check(
                g,
                name,
                "fail",
                "It expired. Rotate it, or revoke it.",
                s,
            ));
        } else if !ends.is_empty() && ends <= soon.as_str() {
            out.push(check(
                g,
                name,
                "warn",
                format!("It expires on {ends}. Rotate it before that day."),
                s,
            ));
        } else if lapsed.contains(&k.id) {
            let detail = "Its access to records stopped: the person who gave it is no longer an owner or admin. Give it again, or take it away.";
            out.push(check(g, name, "fail", detail, s));
        } else if !old.is_empty() {
            let detail = format!(
                "The scopes {} open nothing any more. Make a new key.",
                old.join(", ")
            );
            out.push(check(g, name, "warn", detail, s));
        } else if ends.is_empty()
            && (words(v, "scopes").iter().any(|s| s != "read") || !words(v, WRITES).is_empty())
        {
            out.push(check(
                g,
                name,
                "warn",
                "It can do more than read and never expires.",
                s,
            ));
        } else {
            out.push(check(g, name, "pass", "It works.", s));
        }
    }
}

fn client_checks(clients: &[RecordView], keys: &[RecordView], out: &mut Vec<Value>) {
    let with_key: HashSet<&str> = keys.iter().map(|k| text(&k.values, "client")).collect();
    for c in clients {
        let (g, s, name) = ("API clients", "api-clients", text(&c.values, "name"));
        let (result, detail) = if text(&c.values, "status") == "suspended" {
            ("warn", "It is suspended: its calls are turned down.")
        } else if !with_key.contains(c.id.as_str()) {
            ("fail", "It has no working key.")
        } else if whole(&c.values, "rateLimit") <= 0 {
            (
                "warn",
                "It has no limit of its own, so 60 requests per minute count.",
            )
        } else {
            ("pass", "It has a key and a limit.")
        };
        out.push(check(g, name, result, detail, s));
    }
}

async fn hook_check(
    records: &Records,
    net: &Net,
    org: &str,
    hook: &RecordView,
) -> ApiResult<Value> {
    let v = &hook.values;
    let (g, s, name) = ("Webhooks", "webhooks", text(v, "name"));
    if text(v, "status") == "paused" {
        return Ok(check(g, name, "warn", "It is paused: it gets nothing.", s));
    }
    if let Err(why) = hooks::secret(records, org, &hook.id).await? {
        return Ok(check(g, name, "fail", why, s));
    }
    if let Err(why) = net.reachable(text(v, "url")).await {
        return Ok(check(g, name, "fail", why, s));
    }
    if let Err(why) = catalogue::check_events(&records.definitions(), &words(v, "events")) {
        return Ok(check(g, name, "fail", why, s));
    }
    Ok(match own_state(v) {
        "failing" => check(g, name, "fail", text(v, "lastError"), s),
        "warning" => check(g, name, "warn", text(v, "lastError"), s),
        "idle" => check(g, name, "warn", "Nothing was sent yet. Send a test.", s),
        _ => check(g, name, "pass", "Its address answers.", s),
    })
}

/// Goes through the setup and says what is right and what is not.
pub async fn checks(records: &Records, net: &Net, org: &str, origin: &str) -> ApiResult<Value> {
    let mut out = Vec::new();
    let https = origin.starts_with("https://");
    let (result, detail) = if https {
        ("pass", format!("{origin}{}", catalogue::BASE))
    } else {
        (
            "warn",
            format!("{origin} is not https: keys would travel unprotected."),
        )
    };
    out.push(check("API", "Address", result, detail, "api-docs"));
    let events = event_types(&records.definitions(), None).len();
    let (result, detail) = if events > 0 {
        ("pass", format!("{events} events to choose from."))
    } else {
        (
            "fail",
            "The other portals have not told their events yet. Try again in a minute.".to_owned(),
        )
    };
    out.push(check("API", "Event list", result, detail, "api-docs"));
    let keys = by_status(records, org, KEYS, "revoked").await?;
    let mut lapsed = HashSet::new();
    for k in keys.iter().filter(|k| !records::of(&k.values).is_empty()) {
        if !records::may_give(records, org, text(&k.values, BY)).await? {
            lapsed.insert(k.id.clone());
        }
    }
    key_checks(&keys, &lapsed, &today(), &mut out);
    let clients = by_status(records, org, CLIENTS, "revoked").await?;
    client_checks(&clients, &keys, &mut out);
    for hook in hooks::all(records, org).await? {
        out.push(hook_check(records, net, org, &hook).await?);
    }
    let dead = deliveries::backlog(records, org).await?["dead"]
        .as_u64()
        .unwrap_or_default();
    if dead > 0 {
        let detail = format!("{dead} given up. Send them again when the address works.");
        out.push(check(
            "Webhooks",
            "Deliveries",
            "warn",
            detail,
            "webhook-deliveries",
        ));
    }
    let count = |r: &str| out.iter().filter(|c| c["result"] == r).count();
    let (pass, warn, fail) = (count("pass"), count("warn"), count("fail"));
    Ok(json!({ "checks": out, "pass": pass, "warn": warn, "fail": fail }))
}

// ---- Endpoint tests ----

/// Runs one endpoint that changes nothing, as `person`, and logs it. `given`: its parameters, by name.
pub async fn run_endpoint(
    records: &Records,
    net: &Net,
    org: &str,
    person: &str,
    e: &Endpoint,
    given: &HashMap<String, String>,
) -> ApiResult<Value> {
    if !e.safe() {
        return Err(ApiError::bad_request(
            "Only calls that change nothing can be tested from here.",
        ));
    }
    let caller = Caller {
        org: org.to_owned(),
        org_name: active_org(records, org).await?.unwrap_or_default(),
        person: Some(person.to_owned()),
        ..Caller::default()
    };
    let value = |p: &catalogue::Param| {
        let v = given.get(p.name).map_or("", |v| v.trim());
        let v = if v.is_empty() { p.example } else { v };
        (p.name.to_owned(), v.to_owned())
    };
    let of = |place: &'static str| e.params.iter().filter(move |p| p.place == place);
    let input = Input {
        path: of("path").map(value).collect(),
        query: of("query")
            .map(value)
            .filter(|(_, v)| !v.is_empty())
            .collect(),
        body: Map::new(),
    };
    let correlation = seal::token(12);
    let started = Instant::now();
    let done = api::run(records, net, &caller, e, &input, &correlation).await;
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    let (status, answer, error) = match done {
        Ok((status, v)) => (status, v, None),
        Err(r) => (
            r.status,
            json!({ "error": r.message, "code": r.code }),
            Some(r.message),
        ),
    };
    let mut path = e.full_path();
    for (name, v) in &input.path {
        path = path.replace(&format!("{{{name}}}"), v);
    }
    let ok = status.is_success();
    let entry = Line {
        kind: "api-request",
        status: if ok { "success" } else { "failed" },
        origin: "app",
        summary: format!("Test: {} {path} {}", e.method, status.as_u16()),
        integration: "API test".into(),
        event: e.id.into(),
        correlation: correlation.clone(),
        ms,
        error: error.clone(),
        request: mask::body(&json!({ "by": person, "query": input.query })),
        response: mask::body(&answer),
        ..Line::default()
    };
    logs::write(records, org, &entry).await;
    Ok(json!({
        "id": e.id, "title": e.title, "method": e.method, "path": path, "ok": ok, "status": status.as_u16(), "ms": ms,
        "error": error.map(|e| line(&e, 300)), "correlationId": correlation, "response": mask::body(&answer),
    }))
}

/// Runs every endpoint that changes nothing, with its example values.
pub async fn run_safe(records: &Records, net: &Net, org: &str, person: &str) -> ApiResult<Value> {
    let none = HashMap::new();
    let all: Vec<ApiResult<Value>> = futures::stream::iter(ENDPOINTS.iter().filter(|e| e.safe()))
        .then(|e| run_endpoint(records, net, org, person, e, &none))
        .collect()
        .await;
    let mut items = all.into_iter().collect::<ApiResult<Vec<Value>>>()?;
    for item in &mut items {
        if let Some(o) = item.as_object_mut() {
            o.remove("response");
        }
    }
    let passed = items.iter().filter(|i| i["ok"] == true).count();
    Ok(json!({ "items": items, "passed": passed, "failed": items.len() - passed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(v: Value) -> &'static str {
        own_state(v.as_object().unwrap())
    }

    #[test]
    fn a_record_is_as_well_as_its_last_call() {
        let (early, late) = ("2026-12-01T00:00:00Z", "2026-12-02T00:00:00Z");
        assert_eq!(state(json!({ "status": "active" })), "idle");
        assert_eq!(
            state(json!({ "status": "paused", "lastSuccessAt": early })),
            "off"
        );
        assert_eq!(state(json!({ "status": "failing" })), "failing");
        assert_eq!(
            state(json!({ "lastSuccessAt": early, "lastFailureAt": late })),
            "warning"
        );
        assert_eq!(
            state(json!({ "lastSuccessAt": late, "lastFailureAt": early })),
            "ok"
        );
    }
}
