//! Email and WhatsApp campaigns: checking who gets one and what it looks like, launching, pausing, retrying and
//! copying it, its people and their history, the dashboard, the sending limits, and the public addresses that count
//! opens and clicks. The functions here also serve the MCP tools (`mcp.rs`).

use crate::api_audiences::set_mark;
use crate::api_links::policy;
use crate::api_public::{client_ip, header_str, page, signing_key};
use crate::asks::{self, Ask};
use crate::audiences::Mark;
use crate::campaign_engine::{self as engine, EVENTS, RECIPIENTS, Visit, people, recipients, set};
use crate::campaigns::{self, ByHand, GROUPS, Settings};
use crate::common::{address, conflict, every, fields, live, manager, refuse, save, viewer};
use crate::links;
use crate::own_fields;
use crate::social_campaigns;
use crate::util::{
    DAY_MS, day_key, day_start, hour_of, instant, int, now_ms, num, parse_instant, percent, round2,
    text,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

const PAGE: usize = 25;
/// Opens and clicks per client address and per organization (a minute). Past it the person still gets the picture or
/// the page; the visit is not counted.
const TRACK_LIMIT: portal_engine::ratelimit::Limit =
    portal_engine::ratelimit::Limit::per_minute(120, 6000);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/campaigns/dashboard", get(dashboard_route))
        .route(
            "/o/{org}/campaigns/settings",
            get(settings_route).put(save_settings_route),
        )
        .route("/o/{org}/campaigns/{id}/detail", get(detail_route))
        .route(
            "/o/{org}/campaigns/{id}/people",
            get(people_route).put(hand_route),
        )
        .route("/o/{org}/campaigns/{id}/preview", get(preview_route))
        .route("/o/{org}/campaigns/{id}/test", post(test_route))
        .route("/o/{org}/campaigns/{id}/submit", post(submit_route))
        .route("/o/{org}/campaigns/{id}/duplicate", post(duplicate_route))
        .route("/o/{org}/campaigns/{id}/audience", post(audience_route))
        .route("/o/{org}/campaigns/{id}/do/{action}", post(action_route))
        .route("/o/{org}/campaigns/{id}/recipients", get(recipients_route))
        .route("/o/{org}/campaigns/{id}/recipients.csv", get(csv_route))
        .route(
            "/o/{org}/campaigns/{id}/conversions",
            get(conversions_route),
        )
        .route("/o/{org}/campaign-people/{id}/events", get(events_route))
        .route("/o/{org}/contacts/{id}/campaigns", get(history_route))
        .route("/p/{org}/o/{recipient}/{sig}", get(opened))
        .route("/p/{org}/c/{recipient}/{link}/{sig}", get(clicked))
}

fn status_of(c: &RecordView) -> String {
    text(&c.values, "status").unwrap_or_default()
}

fn is(c: &RecordView, any: &[&str]) -> bool {
    any.contains(&status_of(c).as_str())
}

fn launched(c: &RecordView) -> bool {
    text(&c.values, "launchedAt").is_some()
}

/// Everything a campaign needs before it goes out: its fields, somebody to reach, and a message that fits.
async fn check_ready(
    records: &Records,
    org: &str,
    origin: &str,
    c: &RecordView,
    now: i64,
) -> ApiResult<usize> {
    let problems = own_fields::problems(records, org, &c.values, now).await?;
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    if let Some(stop) = crate::checks::stops(&c.values) {
        return Err(fields(&[stop]));
    }
    if text(&c.values, "channel").as_deref() == Some("whatsapp") {
        let name = text(&c.values, "template").unwrap_or_default();
        let params = text(&c.values, "params").unwrap_or_default();
        let given = params.lines().filter(|l| !l.trim().is_empty()).count();
        if let Some(why) = crate::whatsapp::problem(records, org, &name, given).await? {
            return Err(fields(&[("template", why)]));
        }
        let buttons = crate::whatsapp::buttons(records, org, origin, &name).await?;
        if let Some(why) = crate::wa_buttons::problem(&c.values, &buttons) {
            return Err(fields(&[("buttonLinks", why)]));
        }
        let own = text(&c.values, "mediaUrl");
        if let Err(why) = crate::whatsapp::media(records, org, &name, own).await? {
            return Err(fields(&[("mediaUrl", why)]));
        }
    }
    let all = people(records, org, c, now).await?;
    let reached: Vec<&RecordView> = all
        .iter()
        .filter(|(_, why)| why.is_none())
        .map(|(p, _)| p)
        .collect();
    let Some(first) = reached.first() else {
        return Err(refuse(
            "Nobody in this audience can get the campaign. Check its people.",
        ));
    };
    // Any recipient id has this length, so this message is as long as the real ones.
    engine::compose(
        records,
        org,
        origin,
        c,
        &first.values,
        Some(&"0".repeat(32)),
    )
    .await?;
    Ok(reached.len())
}

/// Launches a campaign now, or at its send time. Its people are listed when it starts, not when it is launched.
pub async fn launch(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    by: &str,
) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    if social_campaigns::is_social(&c) {
        return social_campaigns::act(records, org, &c, "launch", by).await;
    }
    if launched(&c) || !is(&c, &["planned", "pending-approval"]) {
        return Err(conflict("This campaign was launched already."));
    }
    let now = now_ms();
    let reached = check_ready(records, org, origin, &c, now).await?;
    let later = text(&c.values, "scheduledAt").is_some();
    let change = set(vec![
        ("status", json!(if later { "scheduled" } else { "active" })),
        ("launchedAt", json!(instant(now))),
        ("launchedBy", json!(by)),
        ("error", Value::Null),
    ]);
    let c = save(records, org, "campaigns", &c, change, by).await?;
    asks::close(records, org, ("campaign", id), "approved", "Launched", by).await?;
    Ok(json!({ "campaign": c.json(), "reached": reached }))
}

/// Pause, resume, cancel, take back from approval, or send the failed ones again.
pub async fn act(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    action: &str,
    by: &str,
) -> ApiResult<Value> {
    if action == "launch" {
        return launch(records, org, origin, id, by).await;
    }
    let c = live(records, org, "campaigns", id).await?;
    if social_campaigns::is_social(&c) {
        return social_campaigns::act(records, org, &c, action, by).await;
    }
    let now = now_ms();
    let next = match action {
        "withdraw" => {
            if !is(&c, &["pending-approval"]) {
                return Err(conflict("This campaign does not wait for approval."));
            }
            let about = ("campaign", id);
            asks::close(records, org, about, "rejected", "Taken back", by).await?;
            "planned"
        }
        _ if !launched(&c) => {
            return Err(conflict("This campaign was not launched yet."));
        }
        "pause" => {
            if !is(&c, &["active", "scheduled"]) {
                return Err(conflict("Only a running or scheduled campaign can pause."));
            }
            "paused"
        }
        "resume" => {
            if !is(&c, &["paused"]) {
                return Err(conflict("This campaign is not paused."));
            }
            let later = text(&c.values, "scheduledAt")
                .and_then(|t| parse_instant(&t))
                .is_some_and(|t| t > now);
            if later { "scheduled" } else { "active" }
        }
        "cancel" => {
            if !is(&c, &["active", "scheduled", "paused"]) {
                return Err(conflict("This campaign is over already."));
            }
            "cancelled"
        }
        "retry" => return retry(records, org, &c, by).await,
        _ => return Err(ApiError::not_found("There is no such action.")),
    };
    let c = save(
        records,
        org,
        "campaigns",
        &c,
        set(vec![("status", json!(next))]),
        by,
    )
    .await?;
    Ok(json!({ "campaign": c.json() }))
}

/// The failed messages wait again, and the campaign runs until they are gone.
async fn retry(records: &Records, org: &str, c: &RecordView, by: &str) -> ApiResult<Value> {
    if !is(c, &["completed", "failed"]) {
        return Err(conflict("Wait until the campaign is done, then retry."));
    }
    let failed: Vec<RecordView> = recipients(records, org, &c.id)
        .await?
        .into_iter()
        .filter(|r| campaigns::in_group(&r.values, "failed"))
        .collect();
    if failed.is_empty() {
        return Err(refuse("No message failed, so there is nothing to retry."));
    }
    for r in &failed {
        records
            .coll(RECIPIENTS)
            .update_one(
                doc! { "_id": &r.id, "orgId": org },
                doc! { "$unset": { "claim": "" } },
            )
            .await?;
        engine::touch(records, org, &r.id, |v| {
            if text(v, "status").as_deref() != Some("failed") {
                return false;
            }
            let tries = int(v, "attempt").unwrap_or(1);
            v.insert("status".into(), json!("pending"));
            v.insert("attempt".into(), json!(tries + 1));
            for k in ["reason", "task", "queuedAt", "sentAt"] {
                v.insert(k.into(), Value::Null);
            }
            true
        })
        .await?;
    }
    let change = set(vec![("status", json!("active")), ("error", Value::Null)]);
    let c = save(records, org, "campaigns", c, change, by).await?;
    Ok(json!({ "campaign": c.json(), "retried": failed.len() }))
}

/// A planned copy with the same audience, message and people chosen by hand; none of the results.
pub async fn duplicate(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    if social_campaigns::is_social(&c) {
        return social_campaigns::duplicate(records, org, &c, by).await;
    }
    let mut values: Map<String, Value> = [
        "channel",
        "goal",
        "audience",
        "budget",
        "owner",
        "subject",
        "preheader",
        "bodyMode",
        "body",
        "design",
        "template",
        "params",
        "buttonLinks",
        "mediaUrl",
    ]
    .iter()
    .filter_map(|k| Some(((*k).to_owned(), c.values.get(*k)?.clone())))
    .collect();
    let name: String = text(&c.values, "name")
        .unwrap_or_default()
        .chars()
        .take(490)
        .collect();
    values.insert("name".into(), json!(format!("{name} (copy)")));
    values.insert("status".into(), json!("planned"));
    let copy = records
        .create(org, "campaigns", &values, None, &Actor::person(by))
        .await?;
    let hand = engine::by_hand(records, org, id).await?;
    engine::save_by_hand(records, org, &copy.id, &hand, by).await?;
    Ok(json!({ "campaign": copy.json() }))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SubmitInput {
    reviewer: String,
    note: String,
}

/// Sends a campaign to the approval queue; approving it launches it.
pub async fn submit(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    by: &str,
    reviewer: &str,
    note: &str,
) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    if social_campaigns::is_social(&c) {
        return social_campaigns::submit(records, org, &c, by, reviewer, note).await;
    }
    if launched(&c) || !is(&c, &["planned"]) {
        return Err(conflict(
            "Only a planned campaign can be sent for approval.",
        ));
    }
    let reached = check_ready(records, org, origin, &c, now_ms()).await?;
    let name = text(&c.values, "name").unwrap_or_default();
    let ask = Ask {
        kind: "campaign",
        title: format!("Campaign: {name}"),
        reviewer,
        details: format!("Goes to {reached} people. {note}"),
        about: vec![("campaign", id.to_owned())],
    };
    // The approval is checked (the reviewer's address) before the campaign is locked.
    let approval = asks::open(records, org, ask, by).await?;
    let wait = set(vec![("status", json!("pending-approval"))]);
    let c = save(records, org, "campaigns", &c, wait, by).await?;
    Ok(json!({ "campaign": c.json(), "approval": approval.json() }))
}

/// What a decided approval does to its campaign: approved launches it, anything else makes it editable again.
pub async fn decided(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    decision: &str,
    by: &str,
) -> ApiResult<Value> {
    let Ok(c) = live(records, org, "campaigns", id).await else {
        return Ok(Value::Null);
    };
    if !is(&c, &["pending-approval"]) {
        return Ok(Value::Null);
    }
    if decision == "approved" {
        return Ok(launch(records, org, origin, id, by).await?["campaign"].take());
    }
    let back = set(vec![("status", json!("planned"))]);
    Ok(save(records, org, "campaigns", &c, back, by).await?.json())
}

fn searched(values: &Map<String, Value>, name: &str, q: &str) -> bool {
    q.is_empty()
        || [name, "email", "phone", "company"]
            .iter()
            .any(|k| text(values, k).is_some_and(|v| v.to_lowercase().contains(q)))
}

fn tally(reasons: Vec<(String, usize)>) -> Value {
    json!(
        reasons
            .into_iter()
            .map(|(reason, count)| json!({ "reason": reason, "count": count }))
            .collect::<Vec<_>>()
    )
}

/// Who a campaign reaches and who is left out, with the reason. A launched campaign answers from its records.
pub async fn audience_check(
    records: &Records,
    org: &str,
    id: &str,
    show: &str,
    q: &str,
    page: usize,
) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    let all = people(records, org, &c, now_ms()).await?;
    let hand = engine::by_hand(records, org, id).await?;
    let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
    for why in all.iter().filter_map(|(_, why)| *why) {
        *reasons.entry(why).or_default() += 1;
    }
    let out: usize = reasons.values().sum();
    let mut reasons: Vec<(String, usize)> =
        reasons.into_iter().map(|(k, n)| (k.into(), n)).collect();
    reasons.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let q = q.trim().to_lowercase();
    let mut rows: Vec<&(RecordView, Option<&'static str>)> = all
        .iter()
        .filter(|(p, why)| (show == "left-out") == why.is_some() && searched(&p.values, "name", &q))
        .collect();
    rows.sort_by_key(|(p, _)| text(&p.values, "name").unwrap_or_default().to_lowercase());
    let items: Vec<Value> = rows
        .iter()
        .skip(page.saturating_sub(1) * PAGE)
        .take(PAGE)
        .map(|(p, why)| {
            json!({
                "id": p.id, "name": text(&p.values, "name"), "email": text(&p.values, "email"), "phone": text(&p.values, "phone"),
                "company": text(&p.values, "company"), "reason": why, "added": hand.include.contains(&p.id),
            })
        })
        .collect();
    Ok(json!({
        "reached": all.len() - out, "leftOut": out, "reasons": tally(reasons), "items": items, "total": rows.len(),
        "page": page.max(1), "pageSize": PAGE, "hand": hand,
    }))
}

/// Saves the lists and people chosen by hand, while the campaign can still change.
pub async fn set_hand(
    records: &Records,
    org: &str,
    id: &str,
    mut hand: ByHand,
    by: &str,
) -> ApiResult<()> {
    let c = live(records, org, "campaigns", id).await?;
    if launched(&c) || is(&c, &["pending-approval"]) {
        return Err(conflict("The people of this campaign cannot change now."));
    }
    if hand.exclude.len() > 20 || hand.include.len() > 500 || hand.leave_out.len() > 500 {
        return Err(refuse(
            "Choose at most 20 lists, and 500 people each way. Use an audience list for more.",
        ));
    }
    for list in &hand.exclude {
        live(records, org, "audiences", list)
            .await
            .map_err(|_| refuse("One of the lists to leave out no longer exists."))?;
    }
    if !hand.kind.is_empty() {
        let rules = crate::mail_rules::load(records, org).await?;
        if rules.label(&hand.kind).is_none() {
            return Err(fields(&[("kind", "Pick a kind from the list")]));
        }
    }
    // Leaving somebody out wins over adding them.
    let out = hand.leave_out.clone();
    hand.include.retain(|c| !out.contains(c));
    engine::save_by_hand(records, org, id, &hand, by).await
}

/// A person to show the message for: the one asked for, else somebody it reaches, else nobody in particular.
async fn sample(
    records: &Records,
    org: &str,
    c: &RecordView,
    contact: &str,
) -> ApiResult<(Option<String>, Map<String, Value>)> {
    let person = if contact.is_empty() {
        people(records, org, c, now_ms())
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|(_, why)| why.is_none())
            .map(|(p, _)| p)
    } else {
        Some(live(records, org, "contacts", contact).await?)
    };
    Ok(person.map_or_else(|| (None, Map::new()), |p| (Some(p.id), p.values)))
}

/// The message as one person gets it, without tracking, and what still has to be filled in.
pub async fn preview(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    contact: &str,
) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    let (person, values) = sample(records, org, &c, contact).await?;
    let m = engine::compose(records, org, origin, &c, &values, None).await?;
    let own = own_fields::own(records, org).await?;
    let problems: Map<String, Value> = campaigns::problems(&c.values, now_ms(), &own)
        .into_iter()
        .map(|(k, m)| (k.to_owned(), json!(m)))
        .collect();
    let who = campaigns::person(&values, "", &own);
    Ok(json!({
        "contact": person, "name": text(&values, "name"), "to": m.get("toEmail").or(m.get("toPhone")), "channel": m["kind"],
        "subject": m["subject"], "mediaUrl": m.get("mediaUrl"), "preheader": campaigns::fill(&text(&c.values, "preheader").unwrap_or_default(), &who, false),
        "body": m["body"], "problems": if launched(&c) { Map::new() } else { problems },
        "checks": if launched(&c) { Vec::new() } else { crate::checks::of(&c.values) },
        "fields": own_fields::all(&own),
    }))
}

/// Sends the message to at most ten test addresses, filled in for a sample person. Nothing is tracked or counted.
pub async fn send_test(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    to: &[String],
    contact: &str,
    by: &str,
) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    let mut problems = own_fields::problems(records, org, &c.values, now_ms()).await?;
    // A test needs the message, not the audience or the time.
    problems.retain(|(k, _)| !["audience", "scheduledAt"].contains(k));
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let email = text(&c.values, "channel").as_deref() == Some("email");
    let mut to: Vec<String> = to
        .iter()
        .map(|a| a.trim().to_lowercase())
        .filter(|a| !a.is_empty())
        .collect();
    if to.is_empty() && email {
        to = engine::settings(records, org).await?.test_addresses;
    }
    to.sort();
    to.dedup();
    let valid = |a: &String| {
        if email {
            portal_engine::values::is_email(a)
        } else {
            (8..=15).contains(&a.chars().filter(char::is_ascii_digit).count())
        }
    };
    if to.is_empty() {
        return Err(fields(&[("to", "Say where the test goes")]));
    }
    if to.len() > campaigns::MAX_TEST {
        return Err(fields(&[("to", "A test goes to at most 10 addresses")]));
    }
    if let Some(bad) = to.iter().find(|a| !valid(a)) {
        return Err(fields(&[("to", format!("Check this address: {bad}"))]));
    }
    let (_, values) = sample(records, org, &c, contact).await?;
    for address in &to {
        let mut person = values.clone();
        // The test's unsubscribe link is the tester's own, never the sample person's.
        person.insert(if email { "email" } else { "phone" }.into(), json!(address));
        let mut task = engine::compose(records, org, origin, &c, &person, None).await?;
        let name = text(&c.values, "name").unwrap_or_default();
        let title: String = format!("Test to {address} · {name}")
            .chars()
            .take(500)
            .collect();
        task.insert("title".into(), json!(title));
        if email {
            let subject = format!("[Test] {}", task["subject"].as_str().unwrap_or_default());
            task.insert(
                "subject".into(),
                json!(subject.chars().take(500).collect::<String>()),
            );
        }
        records
            .create(org, "tasks", &task, None, &Actor::person(by))
            .await?;
    }
    Ok(json!({ "sent": to }))
}

async fn visits(records: &Records, filter: Document) -> ApiResult<Vec<Document>> {
    Ok(records
        .db
        .collection::<Document>(EVENTS)
        .find(filter)
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?)
}

/// Where and on what people opened a message or pressed its links: the ten most common of each.
fn facts(seen: &[&Document]) -> Value {
    let mut out = Map::new();
    for key in ["device", "os", "browser", "country"] {
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        for e in seen {
            let known = e.get_str(key).ok().filter(|v| !v.is_empty());
            *n.entry(known.unwrap_or("unknown")).or_default() += 1;
        }
        let mut n: Vec<(&str, usize)> = n.into_iter().collect();
        n.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let top = n.iter().take(10);
        let top = top.map(|(v, n)| json!({ "value": v, "count": n }));
        out.insert(key.into(), top.collect());
    }
    Value::Object(out)
}

/// Opens and clicks of each day somebody did one, and of the 24 hours, on the organization's clock.
fn moments(seen: &[&Document], offset: i64) -> (Vec<Value>, Vec<Value>) {
    let mut days: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let mut hours = [[0_usize; 2]; 24];
    for e in seen {
        let at = e.get_i64("at").unwrap_or(0);
        let what = usize::from(e.get_str("kind") == Ok("click"));
        days.entry(day_key(at, offset)).or_default()[what] += 1;
        hours[(hour_of(at, offset) as usize) % 24][what] += 1;
    }
    let days = days
        .iter()
        .map(|(d, [o, c])| json!({ "day": d, "opens": o, "clicks": c }));
    let hours = hours
        .iter()
        .map(|[o, c]| json!({ "opens": o, "clicks": c }));
    (days.collect(), hours.collect())
}

/// A campaign with its funnel, links, devices and why people were left out or not reached.
pub async fn detail(records: &Records, org: &str, origin: &str, id: &str) -> ApiResult<Value> {
    let c = live(records, org, "campaigns", id).await?;
    let rows = recipients(records, org, id).await?;
    let counts: Map<String, Value> = GROUPS
        .iter()
        .map(|g| {
            let n = rows
                .iter()
                .filter(|r| campaigns::in_group(&r.values, g))
                .count();
            ((*g).to_owned(), json!(n))
        })
        .collect();
    let why = |g: &'static str| {
        tally(engine::reasons(
            rows.iter()
                .filter(move |r| campaigns::in_group(&r.values, g)),
        ))
    };
    let seen = visits(records, doc! { "orgId": org, "campaign": id }).await?;
    let people_seen: Vec<&Document> = seen
        .iter()
        .filter(|e| e.get_bool("machine") != Ok(true))
        .collect();
    let mut per_link: BTreeMap<i64, (usize, Vec<&str>)> = BTreeMap::new();
    for e in &people_seen {
        if let Ok(n) = e.get_i64("link") {
            let entry = per_link.entry(n).or_default();
            entry.0 += 1;
            let who = e.get_str("recipient").unwrap_or_default();
            if !entry.1.contains(&who) {
                entry.1.push(who);
            }
        }
    }
    let template = text(&c.values, "template").unwrap_or_default();
    let buttons = crate::whatsapp::buttons(records, org, origin, &template).await?;
    let fixed = crate::wa_buttons::fixed(records, org, &c, &buttons).await?;
    let links: Vec<Value> = campaigns::message_links(&c.values)
        .into_iter()
        .zip(0_i64..)
        .map(|(url, n)| {
            let (clicks, who) = per_link
                .get(&n)
                .map_or((0, 0), |(clicks, who)| (*clicks, who.len()));
            json!({ "url": url, "clicks": clicks, "people": who })
        })
        .collect();
    let mut items = [c];
    let module = records.module("campaigns")?;
    records.with_refs(org, module, &mut items).await?;
    let [c] = items;
    let s = engine::settings(records, org).await?;
    let (days, hours) = moments(&people_seen, s.offset);
    Ok(json!({
        "campaign": c.json(), "counts": counts, "leftOut": why("skipped"), "failures": why("failed"), "links": links, "buttons": fixed,
        "facts": facts(&people_seen), "days": days, "hours": hours,
        "machineOpens": seen.len() - people_seen.len(),
        "quietNow": is(&c, &["active"]) && s.quiet(now_ms()),
    }))
}

fn person_row(r: &RecordView) -> Value {
    let v = &r.values;
    json!({
        "id": r.id, "contact": text(v, "contact"), "name": text(v, "title"), "email": text(v, "email"), "phone": text(v, "phone"),
        "status": text(v, "status"), "reason": text(v, "reason"), "sentAt": text(v, "sentAt"), "deliveredAt": text(v, "deliveredAt"),
        "openedAt": text(v, "openedAt"), "clickedAt": text(v, "clickedAt"), "unsubscribedAt": text(v, "unsubscribedAt"),
        "repliedAt": text(v, "repliedAt"), "opens": int(v, "opens").unwrap_or(0), "clicks": int(v, "clicks").unwrap_or(0),
        "conversions": int(v, "conversions").unwrap_or(0), "revenue": num(v, "revenue").unwrap_or(0.0),
    })
}

pub async fn group_of(
    records: &Records,
    org: &str,
    id: &str,
    which: &str,
    q: &str,
) -> ApiResult<Vec<RecordView>> {
    if !GROUPS.contains(&which) {
        return Err(ApiError::bad_request(format!(
            "which must be one of {}.",
            GROUPS.join(", ")
        )));
    }
    live(records, org, "campaigns", id).await?;
    let q = q.trim().to_lowercase();
    Ok(recipients(records, org, id)
        .await?
        .into_iter()
        .filter(|r| campaigns::in_group(&r.values, which) && searched(&r.values, "title", &q))
        .collect())
}

/// One page of a campaign's people, by what happened to their message.
pub async fn recipient_page(
    records: &Records,
    org: &str,
    id: &str,
    which: &str,
    q: &str,
    page: usize,
) -> ApiResult<Value> {
    let rows = group_of(records, org, id, which, q).await?;
    let items: Vec<Value> = rows
        .iter()
        .skip(page.saturating_sub(1) * PAGE)
        .take(PAGE)
        .map(person_row)
        .collect();
    Ok(json!({ "items": items, "total": rows.len(), "page": page.max(1), "pageSize": PAGE }))
}

/// Keeps a group of a campaign's people as a fixed audience list, for a follow-up.
pub async fn save_audience(
    records: &Records,
    org: &str,
    id: &str,
    which: &str,
    name: &str,
    by: &str,
) -> ApiResult<Value> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(fields(&[(
            "name",
            "Give the list a name of up to 120 characters",
        )]));
    }
    let rows = group_of(records, org, id, which, "").await?;
    let contacts: HashMap<String, RecordView> = every(records, org, "contacts")
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let members: Vec<String> = rows
        .iter()
        .filter_map(|r| text(&r.values, "contact"))
        .filter(|c| contacts.contains_key(c))
        .collect();
    if members.is_empty() {
        return Err(refuse(
            "Nobody is in this group, so there is no list to save.",
        ));
    }
    let values = set(vec![
        ("name", json!(name)),
        ("kind", json!("segment")),
        ("mode", json!("fixed")),
        ("memberCount", json!(members.len())),
        ("syncedAt", json!(instant(now_ms()))),
        ("owner", address(by)),
    ]);
    let list = records
        .create(org, "audiences", &values, None, &Actor::person(by))
        .await?;
    for m in &members {
        set_mark(records, org, &list.id, m, Mark::Stored).await?;
    }
    Ok(json!({ "list": list.json(), "people": members.len() }))
}

/// Every campaign one contact was part of, the newest first.
pub async fn history(records: &Records, org: &str, contact: &str) -> ApiResult<Value> {
    live(records, org, "contacts", contact).await?;
    let docs: Vec<Document> = records
        .coll(RECIPIENTS)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.contact": contact })
        .sort(doc! { "createdAt": -1, "_id": -1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    let rows: Vec<RecordView> = docs.iter().map(RecordView::from_doc).collect();
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut v = person_row(r);
            v["campaign"] = json!(text(&r.values, "campaign"));
            v["campaignName"] = json!(text(&r.values, "campaignName"));
            v["channel"] = json!(text(&r.values, "channel"));
            v["at"] = json!(r.created_at);
            v
        })
        .collect();
    let count = |g: &str| {
        rows.iter()
            .filter(|r| campaigns::in_group(&r.values, g))
            .count()
    };
    Ok(
        json!({ "items": items, "reached": count("reached"), "opened": count("opened"), "clicked": count("clicked") }),
    )
}

/// Everything that happened to one person's message, oldest first.
async fn timeline(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = live(records, org, RECIPIENTS, id).await?;
    let v = &r.values;
    let links = match text(v, "campaign") {
        Some(c) => records
            .get(org, "campaigns", &c)
            .await?
            .map(|c| campaigns::message_links(&c.values))
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let mut out: Vec<(String, Value)> = vec![(
        r.created_at.clone(),
        json!({ "kind": "listed", "detail": text(v, "reason") }),
    )];
    for (key, kind) in [
        ("queuedAt", "queued"),
        ("sentAt", "sent"),
        ("deliveredAt", "delivered"),
        ("repliedAt", "replied"),
        ("unsubscribedAt", "unsubscribed"),
    ] {
        if let Some(at) = text(v, key) {
            out.push((at, json!({ "kind": kind })));
        }
    }
    // A read receipt is an open without a visit.
    let seen = visits(records, doc! { "orgId": org, "recipient": id }).await?;
    if let Some(at) = text(v, "openedAt")
        && !seen.iter().any(|e| e.get_str("kind") == Ok("open"))
    {
        out.push((at, json!({ "kind": "open" })));
    }
    for e in &seen {
        let kind = match (e.get_str("kind"), e.get_bool("machine")) {
            (Ok("open"), Ok(true)) => "machine-open",
            (Ok("open"), _) => "open",
            _ => "click",
        };
        let link = e
            .get_i64("link")
            .ok()
            .and_then(|n| links.get(usize::try_from(n).ok()?));
        let device = [e.get_str("device"), e.get_str("os"), e.get_str("browser")]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        out.push((
            instant(e.get_i64("at").unwrap_or(0)),
            json!({ "kind": kind, "detail": link, "device": device }),
        ));
    }
    out.sort_by_key(|(at, _)| parse_instant(at));
    let items: Vec<Value> = out
        .into_iter()
        .map(|(at, mut v)| {
            v["at"] = json!(at);
            v
        })
        .collect();
    Ok(json!({ "person": person_row(&r), "items": items }))
}

/// Campaign figures of the people reached in a window: the same people's opens and clicks, whenever they came.
#[derive(Default, Clone, Copy)]
pub struct Figures {
    reached: i64,
    opened: i64,
    clicked: i64,
    unsubscribed: i64,
    failed: i64,
    converted: i64,
    revenue: f64,
}

impl Figures {
    pub fn add(&mut self, v: &Map<String, Value>) {
        for (n, g) in [
            (&mut self.reached, "reached"),
            (&mut self.opened, "opened"),
            (&mut self.clicked, "clicked"),
            (&mut self.unsubscribed, "unsubscribed"),
            (&mut self.failed, "failed"),
            (&mut self.converted, "converted"),
        ] {
            *n += i64::from(campaigns::in_group(v, g));
        }
        self.revenue += num(v, "revenue").unwrap_or(0.0);
    }

    pub fn json(self) -> Value {
        json!({
            "reached": self.reached, "opened": self.opened, "clicked": self.clicked, "unsubscribed": self.unsubscribed, "failed": self.failed,
            "openRate": percent(self.opened, self.reached), "clickRate": percent(self.clicked, self.reached),
            "converted": self.converted, "conversionRate": percent(self.converted, self.reached), "revenue": round2(self.revenue),
        })
    }
}

/// The dashboard: figures of a range next to the range before it, by channel and by day, when people open and
/// click, the best campaigns, and what is running, coming up, waiting or in trouble.
pub async fn dashboard(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
    tz: i64,
) -> ApiResult<Value> {
    crate::analytics::window(from, to).map_err(refuse)?;
    let tz = tz.clamp(-840, 840);
    let bound = |day: &str| day_start(day, tz).ok_or_else(|| ApiError::bad_request("Pick days."));
    let (start, end) = (bound(from)?, bound(to)? + DAY_MS);
    let before = start - (end - start);
    let docs: Vec<Document> = records
        .coll(RECIPIENTS)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.queuedAt": { "$gte": instant(before), "$lt": instant(end) } })
        .await?
        .try_collect()
        .await?;
    let (mut now_fig, mut was) = (Figures::default(), Figures::default());
    let mut channels: BTreeMap<String, Figures> = BTreeMap::new();
    let mut days: BTreeMap<String, Figures> = BTreeMap::new();
    let mut day = start;
    while day < end {
        days.insert(day_key(day, tz), Figures::default());
        day += DAY_MS;
    }
    let mut by_campaign: HashMap<String, Figures> = HashMap::new();
    for r in docs.iter().map(RecordView::from_doc) {
        let v = &r.values;
        let at = text(v, "queuedAt")
            .and_then(|t| parse_instant(&t))
            .unwrap_or(before);
        if at < start {
            was.add(v);
            continue;
        }
        now_fig.add(v);
        channels
            .entry(text(v, "channel").unwrap_or_default())
            .or_default()
            .add(v);
        days.entry(day_key(at, tz)).or_default().add(v);
        by_campaign
            .entry(text(v, "campaign").unwrap_or_default())
            .or_default()
            .add(v);
    }
    let mut heat = vec![vec![0_i64; 24]; 7];
    for e in visits(
        records,
        doc! { "orgId": org, "at": { "$gte": start, "$lt": end }, "machine": false },
    )
    .await?
    {
        let at = e.get_i64("at").unwrap_or(0);
        // Day 0 of the epoch was a Thursday; Monday is row 0.
        let weekday = ((at + tz * 60_000).div_euclid(DAY_MS) + 3).rem_euclid(7);
        heat[usize::try_from(weekday).unwrap_or(0)][hour_of(at, tz) as usize] += 1;
    }
    let all: Vec<RecordView> = every(records, org, "campaigns")
        .await?
        .into_iter()
        .filter(|c| {
            campaigns::SENDS.contains(&text(&c.values, "channel").unwrap_or_default().as_str())
        })
        .collect();
    let card = |c: &RecordView| {
        json!({
            "id": c.id, "name": text(&c.values, "name"), "channel": text(&c.values, "channel"), "status": text(&c.values, "status"),
            "scheduledAt": text(&c.values, "scheduledAt"), "error": text(&c.values, "error"), "recipients": int(&c.values, "recipients"),
        })
    };
    let pick = |keep: &dyn Fn(&RecordView) -> bool| {
        all.iter()
            .rev()
            .filter(|c| keep(c))
            .take(5)
            .map(card)
            .collect::<Vec<_>>()
    };
    let mut best: Vec<(&RecordView, Figures)> = all
        .iter()
        .filter_map(|c| Some((c, *by_campaign.get(&c.id)?)))
        .filter(|(_, f)| f.reached > 0)
        .collect();
    best.sort_by(|(_, a), (_, b)| {
        let rate = |f: &Figures| (percent(f.clicked, f.reached), percent(f.opened, f.reached));
        rate(b)
            .partial_cmp(&rate(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(json!({
        "from": from, "to": to, "totals": now_fig.json(), "previous": was.json(), "campaigns": by_campaign.len(),
        "channels": channels.into_iter().map(|(c, f)| { let mut v = f.json(); v["channel"] = json!(c); v }).collect::<Vec<_>>(),
        "days": days.into_iter().map(|(d, f)| { let mut v = f.json(); v["day"] = json!(d); v }).collect::<Vec<_>>(),
        "heat": heat,
        "best": best.into_iter().take(5).map(|(c, f)| { let mut v = f.json(); v["id"] = json!(c.id); v["name"] = json!(text(&c.values, "name")); v["channel"] = json!(text(&c.values, "channel")); v }).collect::<Vec<_>>(),
        "running": pick(&|c| launched(c) && is(c, &["active"])),
        "upcoming": pick(&|c| launched(c) && is(c, &["scheduled"])),
        "attention": pick(&|c| launched(c) && is(c, &["failed", "paused"]) || is(c, &["pending-approval"])),
        "drafts": pick(&|c| !launched(c) && is(c, &["planned"])),
    }))
}

type Res = ApiResult<Json<Value>>;

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListQuery {
    show: String,
    which: String,
    q: String,
    page: Option<usize>,
    contact: String,
    from: String,
    to: String,
    tz: Option<i64>,
}

async fn dashboard_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<ListQuery>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        dashboard(&st.records, &org, &q.from, &q.to, q.tz.unwrap_or(330)).await?,
    ))
}

async fn settings_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Settings>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(engine::settings(&st.records, &org).await?))
}

/// Checks and saves the sending limits.
pub async fn store_settings(
    records: &Records,
    org: &str,
    mut s: Settings,
    by: &str,
) -> ApiResult<Settings> {
    for a in &mut s.test_addresses {
        *a = a.trim().to_lowercase();
    }
    s.test_addresses.retain(|a| !a.is_empty());
    let problems = s.problems();
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    engine::save_settings(records, org, s, by)
        .await?
        .ok_or_else(|| conflict("Someone changed these settings a moment ago. Reload them."))
}

async fn save_settings_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        store_settings(&st.records, &org, s, &who.email).await?,
    ))
}

async fn detail_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        detail(&st.records, &org, &st.cfg.public_origin, &id).await?,
    ))
}

async fn people_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        audience_check(&st.records, &org, &id, &q.show, &q.q, q.page.unwrap_or(1)).await?,
    ))
}

async fn hand_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(hand): Json<ByHand>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    set_hand(&st.records, &org, &id, hand, &who.email).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn preview_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        preview(
            &st.records,
            &org,
            &st.cfg.public_origin,
            &id,
            q.contact.trim(),
        )
        .await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TestInput {
    to: Vec<String>,
    contact: String,
}

async fn test_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<TestInput>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        send_test(
            &st.records,
            &org,
            &st.cfg.public_origin,
            &id,
            &i.to,
            i.contact.trim(),
            &who.email,
        )
        .await?,
    ))
}

async fn submit_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<SubmitInput>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        submit(
            &st.records,
            &org,
            &st.cfg.public_origin,
            &id,
            &who.email,
            &i.reviewer,
            &i.note,
        )
        .await?,
    ))
}

async fn duplicate_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(duplicate(&st.records, &org, &id, &who.email).await?))
}

#[derive(Deserialize)]
struct AudienceInput {
    name: String,
    which: String,
}

async fn audience_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<AudienceInput>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        save_audience(&st.records, &org, &id, &i.which, &i.name, &who.email).await?,
    ))
}

/// Managers launch, pause, resume, cancel and retry; the person who asked for approval may take it back.
async fn action_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> Res {
    let who = if action == "withdraw" {
        viewer(&st, &h, &org).await?
    } else {
        manager(&st, &h, &org).await?
    };
    Ok(Json(
        act(
            &st.records,
            &org,
            &st.cfg.public_origin,
            &id,
            &action,
            &who.email,
        )
        .await?,
    ))
}

fn which(q: &ListQuery) -> &str {
    if q.which.is_empty() { "all" } else { &q.which }
}

async fn recipients_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        recipient_page(&st.records, &org, &id, which(&q), &q.q, q.page.unwrap_or(1)).await?,
    ))
}

async fn csv_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    viewer(&st, &h, &org).await?;
    let rows: Vec<Vec<Value>> = group_of(&st.records, &org, &id, which(&q), &q.q)
        .await?
        .iter()
        .map(|r| {
            let v = person_row(r);
            [
                "name",
                "email",
                "phone",
                "status",
                "reason",
                "sentAt",
                "openedAt",
                "opens",
                "clickedAt",
                "clicks",
                "repliedAt",
                "unsubscribedAt",
                "conversions",
                "revenue",
            ]
            .iter()
            .map(|k| v[*k].clone())
            .collect()
        })
        .collect();
    let head = [
        "Name",
        "Email",
        "Phone",
        "Status",
        "Reason",
        "Sent at",
        "First opened at",
        "Opens",
        "First clicked at",
        "Clicks",
        "Replied at",
        "Unsubscribed at",
        "Results",
        "Revenue",
    ];
    let bytes =
        portal_engine::sheets::write_csv(&head, &rows).map_err(|e| ApiError::internal(&e))?;
    let mut r = bytes.into_response();
    let head = r.headers_mut();
    head.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    head.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"campaign-people.csv\""),
    );
    Ok(r)
}

async fn conversions_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        crate::conversions::list(&st.records, &org, &id).await?,
    ))
}

async fn events_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(timeline(&st.records, &org, &id).await?))
}

async fn history_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(history(&st.records, &org, &id).await?))
}

/// Counts a visit of a person (not of a crawler, not past the rate limit, and without details when they asked not to
/// be tracked). A failure is logged: the person still gets the picture or the page.
async fn visit(st: &AppState, h: &HeaderMap, org: &str, r: &RecordView, link: Option<usize>) {
    let ua = header_str(h, "user-agent").unwrap_or_default();
    let agent = links::parse_agent(ua);
    let flood = st
        .limiter
        .check(
            "marketing-campaign-visit",
            client_ip(h).as_deref(),
            org,
            TRACK_LIMIT,
        )
        .is_err();
    if agent.device == "bot" || flood {
        return;
    }
    let count = async {
        let private = policy(&st.records, org).await?.honour
            && links::consent_signal(header_str(h, "sec-gpc"), header_str(h, "dnt")).is_some();
        let mut v = Visit {
            device: agent.device.to_owned(),
            machine: link.is_none() && ua == "Mozilla/5.0",
            ..Visit::default()
        };
        if !private {
            v.os = agent.os;
            v.browser = agent.browser;
            v.country = header_str(h, "cf-ipcountry")
                .map(str::to_uppercase)
                .filter(|c| c != "XX");
        }
        engine::record(&st.records, org, r, link, &v, now_ms()).await
    };
    if let Err(e) = count.await {
        tracing::warn!(org, error = %e.message, "a campaign visit was not counted");
    }
}

/// A transparent picture of one point.
const DOT: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 1, 0, 1, 0, 0x80, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0x21,
    0xf9, 4, 1, 0, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0, 0x3b,
];

/// The hidden picture of an email. It always answers the picture, so a wrong address tells nothing.
async fn opened(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, recipient, sig)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let key = signing_key(&st.records.db).await?;
    if campaigns::signed(&key, &org, &recipient, "open", &sig)
        && let Ok(r) = live(&st.records, &org, RECIPIENTS, &recipient).await
    {
        visit(&st, &h, &org, &r, None).await;
    }
    let mut res = DOT.into_response();
    let head = res.headers_mut();
    head.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/gif"));
    head.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, private"),
    );
    // Mail is read on other origins; the engine's own policy would hide the picture there.
    head.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("cross-origin"),
    );
    Ok(res)
}

/// A link of a message: counted, then on to the address written in the campaign (never one from the request).
async fn clicked(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, recipient, link, sig)): Path<(String, String, usize, String)>,
) -> ApiResult<Response> {
    let gone = || {
        page(
            StatusCode::NOT_FOUND,
            "Link not found",
            "<p>This link does not exist or is no longer active.</p>",
        )
    };
    let records = &st.records;
    let key = signing_key(&records.db).await?;
    if !campaigns::signed(&key, &org, &recipient, &format!("click:{link}"), &sig) {
        return Ok(gone());
    }
    let r = live(records, &org, RECIPIENTS, &recipient).await.ok();
    let of = match (recipient.strip_prefix(engine::TEST), &r) {
        (Some(campaign), _) => campaign.to_owned(),
        (None, Some(r)) => text(&r.values, "campaign").unwrap_or_default(),
        (None, None) => return Ok(gone()),
    };
    let campaign = records.get(&org, "campaigns", &of).await?;
    let Some((url, c)) =
        campaign.and_then(|c| Some((campaigns::message_links(&c.values).get(link)?.clone(), c)))
    else {
        return Ok(gone());
    };
    if let Some(r) = &r {
        visit(&st, &h, &org, r, Some(link)).await;
    }
    let get = |k: &str| text(&c.values, k).unwrap_or_default();
    let utm = engine::settings(records, &org).await?.utm;
    let to = campaigns::destination(&url, &get("name"), &get("channel"), utm);
    Ok(Redirect::to(&to).into_response())
}
