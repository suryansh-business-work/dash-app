//! Campaigns that go out again by themselves, every few days, weeks or months. Each time is a campaign of its own with
//! its own people and figures: a copy of the first one as it is written at that moment, to whoever is in the audience
//! then. People an earlier one reached can be left out, so a live list like "joined last week" works as a journey.

use crate::api_campaigns::{duplicate, launch};
use crate::campaign_engine::{by_hand, recipients, save_by_hand, set, settings};
use crate::campaigns::{SENDS, in_group};
use crate::common::{RunStep, conflict, fields, live, log_run, manager, refuse, save, viewer};
use crate::store::{self, Kept, Row};
use crate::util::{DAY_MS, day_key, day_start, instant, now_ms, parse_instant, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::{days_from_civil, parse_date};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const SERIES: &str = "_campaign_series";
/// Times kept with a series, newest last; the campaigns themselves stay.
const KEEP_RUNS: usize = 100;
/// Times in a row that may fail before the series stops by itself.
const MAX_FAILED: usize = 3;
const NOBODY: &str = "Nobody new in the audience";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Plan {
    /// 1 to 90 of the unit.
    pub every: i64,
    /// "day", "week" or "month".
    pub unit: String,
    /// The first time, as an ISO 8601 time in the future. Later ones keep its day and time.
    pub first: String,
    /// The last moment it may go out, as an ISO 8601 time; empty for no end.
    pub until: String,
    /// Leave out the people an earlier time reached.
    pub new_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub at: i64,
    /// The campaign that went out; empty when none did.
    pub campaign: String,
    pub note: String,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    /// The campaign it repeats.
    pub campaign: String,
    pub plan: Plan,
    /// Empty once it is over.
    pub next: Option<i64>,
    /// How many times have passed since the first.
    pub turn: i64,
    pub runs: Vec<Run>,
    /// Why it is over.
    pub ended: String,
}

impl Kept for Series {
    const COLL: &'static str = SERIES;
    const GONE: &'static str = "This campaign does not repeat.";
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/campaigns/{id}/series",
            get(show_route).post(start_route),
        )
        .route("/o/{org}/campaigns/{id}/series/stop", post(stop_route))
}

impl Plan {
    fn problems(&self, now: i64) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if !(1..=90).contains(&self.every) {
            out.push(("every", "Enter a whole number from 1 to 90"));
        }
        if !["day", "week", "month"].contains(&self.unit.as_str()) {
            out.push(("unit", "Pick days, weeks or months"));
        }
        let first = parse_instant(&self.first);
        if first.is_none_or(|t| t <= now) {
            out.push(("first", "Pick a moment in the future"));
        }
        let until = parse_instant(&self.until);
        if !self.until.is_empty() && until.is_none_or(|u| first.is_some_and(|f| u <= f)) {
            out.push(("until", "The end is after the first time"));
        }
        out
    }

    /// The moment of a turn (0 is the first). Months keep the day, or take the month's last one, on the organization's
    /// clock.
    fn moment(&self, turn: i64, offset: i64) -> Option<i64> {
        let first = parse_instant(&self.first)?;
        let n = turn * self.every;
        match self.unit.as_str() {
            "day" => return Some(first + n * DAY_MS),
            "week" => return Some(first + n * 7 * DAY_MS),
            _ => {}
        }
        let day = day_key(first, offset);
        let (y, m, d) = parse_date(&day)?;
        let months = y * 12 + i64::from(m) - 1 + n;
        let of = |months: i64| {
            let m = u32::try_from(months.rem_euclid(12)).unwrap_or(0) + 1;
            days_from_civil(months.div_euclid(12), m, 1)
        };
        let start = of(months);
        let last = of(months + 1) - start;
        let date = start + i64::from(d).min(last) - 1;
        let time = first - day_start(&day, offset)?;
        let civil = portal_engine::values::civil_from_days(date);
        Some(day_start(&civil, offset)? + time)
    }

    /// The first turn after `turn` that lies after `now`, with its moment; None when the plan is over by then.
    fn after(&self, turn: i64, now: i64, offset: i64) -> Option<(i64, i64)> {
        let until = parse_instant(&self.until);
        (turn + 1..turn + 5000)
            .find_map(|t| Some((t, self.moment(t, offset)?)).filter(|(_, at)| *at > now))
            .filter(|(_, at)| until.is_none_or(|u| *at <= u))
    }
}

// ---- Showing, starting and stopping ----

/// The series a campaign began, or is one time of.
async fn of_campaign(
    records: &Records,
    org: &str,
    campaign: &str,
) -> ApiResult<Option<Row<Series>>> {
    let f = doc! { "$or": [{ "data.campaign": campaign }, { "data.runs.campaign": campaign }] };
    Ok(store::find::<Series>(records, org, f)
        .await?
        .into_iter()
        .next())
}

fn json_of(row: &Row<Series>) -> Value {
    let s = &row.data;
    let runs: Vec<Value> = s
        .runs
        .iter()
        .rev()
        .map(|r| json!({ "at": instant(r.at), "campaign": r.campaign, "note": r.note, "ok": r.ok }))
        .collect();
    json!({
        "campaign": s.campaign, "plan": s.plan, "next": s.next.map(instant), "ended": s.ended, "runs": runs,
        "by": row.by,
    })
}

pub async fn show(records: &Records, org: &str, campaign: &str) -> ApiResult<Value> {
    live(records, org, "campaigns", campaign).await?;
    let row = of_campaign(records, org, campaign).await?;
    Ok(json!({ "series": row.as_ref().map(json_of) }))
}

/// Starts repeating a campaign, or replaces the plan it has. The campaign itself stays as it is: every time is a copy.
pub async fn start(
    records: &Records,
    org: &str,
    campaign: &str,
    plan: Plan,
    by: &str,
) -> ApiResult<Value> {
    let now = now_ms();
    let problems = plan.problems(now);
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let c = live(records, org, "campaigns", campaign).await?;
    if !SENDS.contains(&text(&c.values, "channel").unwrap_or_default().as_str()) {
        return Err(refuse("Only email and WhatsApp campaigns can repeat."));
    }
    let missing = crate::own_fields::problems(records, org, &c.values, 0).await?;
    if let Some((_, why)) = missing.iter().find(|(k, _)| *k != "scheduledAt") {
        return Err(refuse(format!("Finish the campaign first: {why}.")));
    }
    let first = parse_instant(&plan.first);
    let data = Series {
        campaign: campaign.to_owned(),
        plan,
        next: first,
        turn: 0,
        runs: Vec::new(),
        ended: String::new(),
    };
    match of_campaign(records, org, campaign).await? {
        Some(r) if r.data.campaign != campaign => {
            return Err(refuse(
                "This campaign is one time of a series already. Open the campaign it repeats.",
            ));
        }
        Some(mut r) => {
            r.data = Series {
                runs: r.data.runs.clone(),
                ..data
            };
            by.clone_into(&mut r.by);
            store::put(records, &r).await?;
        }
        None => {
            store::add(records, org, data, by).await?;
        }
    }
    show(records, org, campaign).await
}

pub async fn stop(records: &Records, org: &str, campaign: &str) -> ApiResult<Value> {
    let found = of_campaign(records, org, campaign).await?;
    let Some(mut r) = found.filter(|r| r.data.next.is_some()) else {
        return Err(conflict("This campaign does not repeat."));
    };
    r.data.next = None;
    "Stopped by hand".clone_into(&mut r.data.ended);
    store::put(records, &r).await?;
    show(records, org, campaign).await
}

// ---- Going out ----

/// Sends every series whose time has come. The next moment is written first, so no time goes out twice.
pub async fn run(records: &Records, org: &str, origin: &str, now: i64) -> ApiResult<()> {
    let due = doc! { "data.next": { "$lte": now } };
    for mut row in store::find::<Series>(records, org, due).await? {
        let offset = settings(records, org).await?.offset;
        let next = row.data.plan.after(row.data.turn, now, offset);
        row.data.next = next.map(|(_, at)| at);
        row.data.turn = next.map_or(row.data.turn, |(t, _)| t);
        if next.is_none() {
            "All times went out".clone_into(&mut row.data.ended);
        }
        let Ok(mut row) = store::put(records, &row).await else {
            continue;
        };
        let source = live(records, org, "campaigns", &row.data.campaign).await;
        let Ok(source) = source else {
            row.data.next = None;
            "The campaign was deleted".clone_into(&mut row.data.ended);
            store::put(records, &row).await?;
            continue;
        };
        let name = text(&source.values, "name").unwrap_or_default();
        let done = send(records, org, origin, &source, &row, now).await?;
        let step = RunStep {
            label: "Sent again".into(),
            ok: done.ok,
            detail: done.note.clone(),
        };
        row.data.runs.push(done);
        let skip = row.data.runs.len().saturating_sub(KEEP_RUNS);
        row.data.runs.drain(..skip);
        let failed = row.data.runs.iter().rev().take_while(|r| !r.ok).count();
        if failed >= MAX_FAILED && row.data.next.is_some() {
            row.data.next = None;
            "It failed three times in a row".clone_into(&mut row.data.ended);
        }
        store::put(records, &row).await?;
        let title = format!("Repeats: {name}");
        log_run(
            &records.db,
            org,
            "campaigns",
            &title,
            "schedule",
            now,
            &[step],
        )
        .await;
    }
    Ok(())
}

/// One time: a copy of the campaign goes out. A copy that cannot is put away again, with the reason in the run.
async fn send(
    records: &Records,
    org: &str,
    origin: &str,
    source: &RecordView,
    row: &Row<Series>,
    now: i64,
) -> ApiResult<Run> {
    let copy = duplicate(records, org, &source.id, &row.by).await?;
    let id = copy["campaign"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let sent = copy_out(records, org, origin, source, row, &id, now).await;
    let (ok, note) = match sent {
        Ok(reached) => (true, format!("Goes to {reached} people")),
        Err(note) => (note == NOBODY, note),
    };
    let went = ok && note != NOBODY;
    if !went {
        let by = Actor::person(&row.by);
        records
            .set_deleted(org, "campaigns", &id, true, None, &by)
            .await?;
    }
    Ok(Run {
        at: now,
        campaign: if went { id } else { String::new() },
        note,
        ok,
    })
}

async fn copy_out(
    records: &Records,
    org: &str,
    origin: &str,
    source: &RecordView,
    row: &Row<Series>,
    id: &str,
    now: i64,
) -> Result<u64, String> {
    let offset = settings(records, org).await.map_err(|e| e.message)?.offset;
    let copy = live(records, org, "campaigns", id)
        .await
        .map_err(|e| e.message)?;
    let name = text(&source.values, "name").unwrap_or_default();
    let name: String = name.chars().take(480).collect();
    let named = set(vec![(
        "name",
        json!(format!("{name} ({})", day_key(now, offset))),
    )]);
    save(records, org, "campaigns", &copy, named, &row.by)
        .await
        .map_err(|e| e.message)?;
    if row.data.plan.new_only {
        let before = row.data.runs.iter().map(|r| r.campaign.as_str());
        leave_out_reached(
            records,
            org,
            before.chain([source.id.as_str()]),
            id,
            &row.by,
        )
        .await
        .map_err(|e| e.message)?;
        let copy = live(records, org, "campaigns", id)
            .await
            .map_err(|e| e.message)?;
        let all = crate::campaign_engine::people(records, org, &copy, now)
            .await
            .map_err(|e| e.message)?;
        if all.iter().all(|(_, why)| why.is_some()) {
            return Err(NOBODY.into());
        }
    }
    let r = launch(records, org, origin, id, &row.by)
        .await
        .map_err(|e| {
            let first = e.extra.as_ref().and_then(|(_, v)| v.as_object());
            let first = first.and_then(|f| f.values().next()?.as_str().map(str::to_owned));
            first.unwrap_or(e.message)
        })?;
    Ok(r["reached"].as_u64().unwrap_or(0))
}

/// Everybody an earlier campaign of the series reached is left out of this one.
async fn leave_out_reached<'a>(
    records: &Records,
    org: &str,
    earlier: impl Iterator<Item = &'a str>,
    id: &str,
    by: &str,
) -> ApiResult<()> {
    let mut hand = by_hand(records, org, id).await?;
    let mut out: BTreeSet<String> = hand.leave_out.iter().cloned().collect();
    for c in earlier.filter(|c| !c.is_empty()) {
        for r in recipients(records, org, c).await? {
            if in_group(&r.values, "reached") || in_group(&r.values, "waiting") {
                out.extend(text(&r.values, "contact"));
            }
        }
    }
    hand.include.retain(|c| !out.contains(c));
    hand.leave_out = out.into_iter().collect();
    save_by_hand(records, org, id, &hand, by).await
}

// ---- Routes and MCP ----

async fn show_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(show(&st.records, &org, &id).await?))
}

async fn start_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(plan): Json<Plan>,
) -> ApiResult<Json<Value>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(start(&st.records, &org, &id, plan, &who.email).await?))
}

async fn stop_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&st, &h, &org).await?;
    Ok(Json(stop(&st.records, &org, &id).await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Id {
    /// The id of an email or WhatsApp campaign.
    campaign_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Start {
    campaign_id: String,
    plan: Plan,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_campaign_series",
            "Whether a campaign goes out again by itself: how often, when next, and what each time did.",
            |c: ToolCall, a: Id| async move { show(&c.state.records, &c.org, &a.campaign_id).await },
        ),
        McpTool::write(
            "repeat_campaign",
            "Lets a finished email or WhatsApp campaign go out again every few days, weeks or months, to whoever is in its audience then. It sends to real people without asking again.",
            |c: ToolCall, a: Start| async move {
                start(&c.state.records, &c.org, &a.campaign_id, a.plan, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "stop_campaign_series",
            "Stops a campaign from going out again. What went out stays.",
            |c: ToolCall, a: Id| async move { stop(&c.state.records, &c.org, &a.campaign_id).await },
        )
        .confirmed(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, World, world};
    use axum::http::{Method, StatusCode};

    fn at(s: &str) -> i64 {
        parse_instant(s).unwrap()
    }

    fn plan(every: i64, unit: &str, first: &str) -> Plan {
        Plan {
            every,
            unit: unit.into(),
            first: first.into(),
            ..Plan::default()
        }
    }

    #[test]
    fn counts_days_weeks_and_months() {
        let p = plan(3, "day", "2026-01-30T10:00:00Z");
        assert_eq!(p.moment(2, 0), Some(at("2026-02-05T10:00:00Z")));
        let p = plan(2, "week", "2026-01-30T10:00:00Z");
        assert_eq!(p.moment(1, 0), Some(at("2026-02-13T10:00:00Z")));
        let p = plan(1, "month", "2026-01-31T10:00:00Z");
        assert_eq!(p.moment(1, 0), Some(at("2026-02-28T10:00:00Z")));
        assert_eq!(p.moment(2, 0), Some(at("2026-03-31T10:00:00Z")));
        assert_eq!(p.moment(12, 0), Some(at("2027-01-31T10:00:00Z")));
        // 1 February in India is still 31 January in UTC.
        let p = plan(1, "month", "2026-01-31T20:00:00Z");
        assert_eq!(p.moment(1, 330), Some(at("2026-02-28T20:00:00Z")));
        // What was missed is skipped, and the end counts.
        let mut p = plan(1, "day", "2026-01-01T10:00:00Z");
        let now = at("2026-01-05T11:00:00Z");
        assert_eq!(p.after(0, now, 0), Some((5, at("2026-01-06T10:00:00Z"))));
        p.until = "2026-01-06T09:00:00Z".into();
        assert_eq!(p.after(0, now, 0), None);
    }

    async fn runs(w: &World, c: &str) -> Value {
        let path = format!("/campaigns/{c}/series");
        w.ok(&w.member, Method::GET, &path, None).await["series"].clone()
    }

    #[tokio::test]
    async fn a_campaign_repeats_to_new_people_only() {
        let w = world().await;
        w.no_quiet(json!({})).await;
        let (list, _) = w.audience().await;
        let c = w.email(&list).await;
        let path = format!("/campaigns/{c}/series");
        assert_eq!(runs(&w, &c).await, Value::Null);
        let soon = now_ms() + 3_600_000;
        let body = json!({ "every": 1, "unit": "week", "first": instant(soon), "newOnly": true });
        let (no, bad) = (StatusCode::FORBIDDEN, StatusCode::UNPROCESSABLE_ENTITY);
        w.refused(&w.member, Method::POST, &path, Some(body.clone()), no)
            .await;
        let wrong =
            json!({ "every": 0, "unit": "year", "first": "2020-01-01T00:00:00Z", "until": "x" });
        let e = w
            .refused(&w.owner, Method::POST, &path, Some(wrong), bad)
            .await;
        assert_eq!(e["fields"].as_object().unwrap().len(), 4);
        let s = w
            .ok(&w.owner, Method::POST, &path, Some(body.clone()))
            .await;
        assert_eq!(s["series"]["next"], instant(soon));

        let r = &w.h.records;
        let origin = "https://m.example";
        run(r, ORG, origin, soon - 1000).await.unwrap();
        assert_eq!(runs(&w, &c).await["runs"], json!([]));
        let first = soon + 1000;
        run(r, ORG, origin, first).await.unwrap();
        run(r, ORG, origin, first).await.unwrap();
        let s = runs(&w, &c).await;
        assert_eq!(s["runs"].as_array().unwrap().len(), 1, "{s}");
        assert_eq!(s["runs"][0]["note"], "Goes to 2 people");
        assert_eq!(s["next"], instant(soon + 7 * DAY_MS));
        let copy = s["runs"][0]["campaign"].as_str().unwrap().to_owned();
        let v = w.values("campaigns", &copy).await;
        let day = day_key(first, 330);
        assert_eq!(v["name"], json!(format!("Spring sale ({day})")));
        // One time of the series shows it too, and cannot start one of its own.
        assert_eq!(runs(&w, &copy).await["campaign"], json!(c));
        let of_copy = format!("/campaigns/{copy}/series");
        w.refused(&w.owner, Method::POST, &of_copy, Some(body.clone()), bad)
            .await;
        w.pass(now_ms()).await;

        // Nobody new: nothing goes out, and that is no failure.
        let week = soon + 7 * DAY_MS + 1;
        run(r, ORG, origin, week).await.unwrap();
        let s = runs(&w, &c).await;
        assert_eq!(
            (&s["runs"][0]["note"], &s["runs"][0]["ok"]),
            (&json!(NOBODY), &json!(true))
        );
        let eve = json!({ "name": "Eve", "email": "eve@example.com" });
        w.seed("contacts", eve).await;
        run(r, ORG, origin, week + 7 * DAY_MS).await.unwrap();
        let s = runs(&w, &c).await;
        assert_eq!(s["runs"][0]["note"], "Goes to 1 people");

        let stop = format!("{path}/stop");
        let s = w.ok(&w.owner, Method::POST, &stop, None).await;
        assert_eq!(
            (&s["series"]["next"], &s["series"]["ended"]),
            (&Value::Null, &json!("Stopped by hand"))
        );
        w.refused(&w.owner, Method::POST, &stop, None, StatusCode::CONFLICT)
            .await;
        // Starting again keeps what went out.
        let s = w.ok(&w.owner, Method::POST, &path, Some(body)).await;
        assert_eq!(s["series"]["runs"].as_array().unwrap().len(), 3);
        w.h.drop().await;
    }

    #[tokio::test]
    async fn a_series_that_cannot_go_on_stops() {
        let w = world().await;
        let (list, people) = w.audience().await;
        let c = w.email(&list).await;
        let first = now_ms() + 60_000;
        let mut mcp = w.h.mcp().await;
        let args = json!({ "org": ORG, "campaign_id": c, "reason": "weekly", "confirm": true, "plan": { "every": 1, "unit": "day", "first": instant(first) } });
        mcp.call("repeat_campaign", args).await.unwrap();
        for p in people {
            w.call(&w.owner, Method::DELETE, &format!("/m/contacts/{p}"), None)
                .await;
        }
        let r = &w.h.records;
        for d in 0..4 {
            run(r, ORG, "https://m.example", first + d * DAY_MS + 1000)
                .await
                .unwrap();
        }
        let args = json!({ "org": ORG, "campaign_id": c });
        let s = mcp.call("get_campaign_series", args).await.unwrap()["series"].clone();
        assert_eq!(s["runs"].as_array().unwrap().len(), 3);
        assert_eq!(s["ended"], "It failed three times in a row");
        assert_eq!(s["runs"][0]["ok"], false);
        let left = w.rows("campaigns").await;
        assert_eq!(left.len(), 1, "the copies are put away");

        // A deleted campaign ends its series; an unfinished one cannot start.
        let c2 = w.email(&list).await;
        let path = format!("/campaigns/{c2}/series");
        let body = json!({ "every": 1, "unit": "day", "first": instant(first), "until": instant(first + DAY_MS) });
        w.ok(&w.owner, Method::POST, &path, Some(body.clone()))
            .await;
        w.call(
            &w.owner,
            Method::DELETE,
            &format!("/m/campaigns/{c2}"),
            None,
        )
        .await;
        run(r, ORG, "https://m.example", first + 1000)
            .await
            .unwrap();
        let rows = store::find::<Series>(r, ORG, doc! { "data.campaign": &c2 })
            .await
            .unwrap();
        assert_eq!(rows[0].data.ended, "The campaign was deleted");
        let bare = json!({ "name": "B", "channel": "email", "status": "planned" });
        let social = json!({ "name": "B", "channel": "social", "status": "planned" });
        for v in [bare, social] {
            let id = w.seed("campaigns", v).await;
            let path = format!("/campaigns/{id}/series");
            let bad = StatusCode::UNPROCESSABLE_ENTITY;
            w.refused(&w.owner, Method::POST, &path, Some(body.clone()), bad)
                .await;
        }
        let args = json!({ "org": ORG, "campaign_id": c, "reason": "x", "confirm": true });
        assert!(mcp.call("stop_campaign_series", args).await.is_err());
        w.h.drop().await;
    }
}
