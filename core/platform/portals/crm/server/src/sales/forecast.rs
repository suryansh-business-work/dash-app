//! `GET /api/o/{org}/crm/sales/forecast`: what the open deals may bring (value times chance, by month), a score with
//! its reasons for each of them, and plain sentences about what stands out: deals that do not move, close dates that
//! passed, the lead source that converts best and who wins the most.
//!
//! A deal's `stageSince` and `closedOn` are written when its stage changes ([`dates`]). Everything is worked out when
//! it is asked for, so it is never old.

use super::{ACTIVITIES, DEALS};
use crate::leads::comms::COMMS;
use crate::leads::service;
use crate::rules::text;
use crate::store;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::clock::Clock;
use portal_engine::error::ApiResult;
use portal_engine::extension::Draft;
use portal_engine::http::AppState;
use portal_engine::kit::{ms, now_ms};
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// Time zones differ from UTC by whole quarters of an hour.
const QUARTER: i64 = 15 * 60 * 1000;
const DAY: i64 = 86_400_000;
/// A deal that stays this long in one stage is stuck.
const STUCK_DAYS: i64 = 30;
/// A reply this old still counts.
const REPLY_DAYS: i64 = 30;
/// Leads a source needs before it is compared with the others.
const ENOUGH: usize = 5;
const LEADS: usize = 50_000;
const LISTED: usize = 200;
const OWNERS: usize = 5;

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/crm/sales/forecast", get(answer))
}

async fn answer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(forecast(&state.records, &org).await?))
}

fn closed(stage: &str) -> bool {
    matches!(stage, "won" | "lost")
}

/// The day a deal entered its stage, and the day it was won or lost.
pub async fn dates(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    let stage = draft.text("stage").to_owned();
    let same = draft.was("stage") == stage;
    if draft.module != DEALS || (same && !draft.was("stageSince").is_empty()) {
        return Ok(());
    }
    // A deal from before these dates were kept says nothing until it moves.
    if same && !stage.is_empty() && !draft.was("name").is_empty() {
        return Ok(());
    }
    let now = Clock::of(records, &draft.org).await?.now().await?;
    let today = json!(now.chars().take(10).collect::<String>());
    draft.values.insert("stageSince".into(), today.clone());
    if closed(&stage) {
        draft.values.insert("closedOn".into(), today);
    } else {
        draft.values.remove("closedOn");
    }
    Ok(())
}

fn num(v: &Map<String, Value>, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

/// The chance of winning: what somebody wrote, else what is usual for the stage.
pub fn chance(values: &Map<String, Value>) -> f64 {
    num(values, "probability").map_or_else(
        || match text(values, "stage").unwrap_or_default().as_str() {
            "won" => 100.0,
            "negotiation" => 70.0,
            "proposal" => 40.0,
            "lost" => 0.0,
            _ => 15.0,
        },
        |p| p.clamp(0.0, 100.0),
    )
}

/// What the score of a deal is made from, in days before (or until) today.
#[derive(Debug, Default, Clone)]
pub struct Facts {
    pub chance: f64,
    pub in_stage: i64,
    pub last_touch: Option<i64>,
    pub overdue: usize,
    pub replied: bool,
    pub closes_in: Option<i64>,
}

/// 0 to 100, with one line for each thing that counts and its points.
pub fn score(f: &Facts) -> (i64, Vec<Value>) {
    let mut lines: Vec<(i64, i64, String)> = Vec::new();
    #[allow(clippy::cast_possible_truncation)]
    let stage = (f.chance * 0.3).round() as i64;
    lines.push((
        stage,
        30,
        format!("{}% chance of winning", f.chance.round()),
    ));
    let days = |n: i64| {
        if n == 1 {
            "1 day".to_owned()
        } else {
            format!("{n} days")
        }
    };
    let moving = if f.in_stage <= 14 {
        15
    } else if f.in_stage <= STUCK_DAYS {
        8
    } else {
        0
    };
    lines.push((moving, 15, format!("{} in this stage", days(f.in_stage))));
    lines.push(match f.last_touch {
        Some(0) => (20, 20, "Last activity today".to_owned()),
        Some(n) if n <= 7 => (20, 20, format!("Last activity {} ago", days(n))),
        Some(n) if n <= 21 => (10, 20, format!("Last activity {} ago", days(n))),
        Some(n) => (0, 20, format!("Nothing happened for {}", days(n))),
        None => (0, 20, "No activity yet".to_owned()),
    });
    lines.push(match f.overdue {
        0 => (10, 10, "No overdue tasks".to_owned()),
        1 => (0, 10, "1 overdue task".to_owned()),
        n => (0, 10, format!("{n} overdue tasks")),
    });
    lines.push(if f.replied {
        (15, 15, format!("They wrote in the last {REPLY_DAYS} days"))
    } else {
        (0, 15, format!("No message from them in {REPLY_DAYS} days"))
    });
    lines.push(match f.closes_in {
        None => (0, 10, "No close date".to_owned()),
        Some(n) if n < 0 => (0, 10, format!("Close date passed {} ago", days(-n))),
        Some(0) => (10, 10, "Closes today".to_owned()),
        Some(n) if n <= 90 => (10, 10, format!("Closes in {}", days(n))),
        Some(n) => (5, 10, format!("Closes only in {}", days(n))),
    });
    let sum = lines.iter().map(|(p, _, _)| p).sum();
    let reasons = lines.into_iter();
    let reasons = reasons.map(|(p, of, why)| json!({ "points": p, "of": of, "text": why }));
    (sum, reasons.collect())
}

/// The newest message of each lead and contact in the last days.
async fn replies(records: &Records, org: &str) -> ApiResult<HashMap<String, i64>> {
    let since = DateTime::from_millis(now_ms() - REPLY_DAYS * DAY);
    let found: Vec<Document> = store::coll(&records.db, COMMS)
        .find(doc! { "org": org, "direction": "INBOUND", "createdAt": { "$gte": since } })
        .projection(doc! { "lead": 1, "contact": 1, "createdAt": 1 })
        .await?
        .try_collect()
        .await?;
    let mut out = HashMap::new();
    for d in &found {
        let at = d
            .get_datetime("createdAt")
            .map_or(0, |t| t.timestamp_millis());
        for id in ["lead", "contact"].iter().filter_map(|k| d.get_str(k).ok()) {
            let newest = out.entry(id.to_owned()).or_insert(at);
            *newest = at.max(*newest);
        }
    }
    out.remove("");
    Ok(out)
}

/// How well each lead source converts, for the ones with enough leads: label, won, all.
async fn sources(records: &Records, org: &str) -> ApiResult<Vec<(String, usize, usize)>> {
    let leads = service::every_lead(records, org, LEADS).await?;
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let mut by: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for l in &leads {
        let of = |k: &str| text(&l.values, k).unwrap_or_default();
        let source = of("leadSource");
        if source.is_empty() {
            continue;
        }
        let status = of("status");
        let stages = pipelines.of(&of("leadType"));
        let won = stages.iter().any(|s| s.key == status && s.outcome == "won");
        let row = by.entry(source).or_default();
        row.0 += usize::from(won);
        row.1 += 1;
    }
    let names: HashMap<String, String> = service::labelled(records, org, "leadSource")
        .into_iter()
        .collect();
    Ok(by
        .into_iter()
        .filter(|(_, (_, all))| *all >= ENOUGH)
        .map(|(k, (won, all))| (names.get(&k).cloned().unwrap_or(k), won, all))
        .collect())
}

/// "Referral converts 3 times better than the other sources."
#[allow(clippy::cast_precision_loss)]
pub fn best_source(rows: &[(String, usize, usize)]) -> Option<String> {
    let rate = |won: usize, all: usize| won as f64 / all.max(1) as f64;
    let best = rows
        .iter()
        .max_by(|a, b| rate(a.1, a.2).total_cmp(&rate(b.1, b.2)))?;
    let others = rows.iter().filter(|r| r.0 != best.0);
    let (won, all) = others.fold((0, 0), |s, r| (s.0 + r.1, s.1 + r.2));
    if best.1 == 0 || all == 0 {
        return None;
    }
    let (top, rest) = (rate(best.1, best.2), rate(won, all));
    let share = (top * 100.0).round();
    if rest == 0.0 {
        return Some(format!(
            "{} converts {share}% of its leads. No other source has won one yet.",
            best.0
        ));
    }
    let times = (top / rest * 10.0).round() / 10.0;
    (times >= 1.5).then(|| {
        format!(
            "{} converts {times} times better than the other sources ({share}% of its leads).",
            best.0
        )
    })
}

fn day_of(text: &str) -> Option<i64> {
    let day: String = text.chars().take(10).collect();
    ms(&format!("{day}T00:00:00Z")).map(|at| at / DAY)
}

struct Open<'a> {
    deal: &'a RecordView,
    value: f64,
    in_stage: i64,
    closes_in: Option<i64>,
    json: Value,
}

pub async fn forecast(records: &Records, org: &str) -> ApiResult<Value> {
    let now = Clock::of(records, org).await?.now().await?;
    let today = day_of(&now).unwrap_or_default();
    // Moments are kept in UTC; the days counted here are the organization's.
    let shift = ms(&format!("{}:00Z", now.replacen(' ', "T", 1))).map_or(0, |local| {
        (local - now_ms() + QUARTER / 2).div_euclid(QUARTER) * QUARTER
    });
    let local_day = |at: &str| {
        if at.len() > 10 {
            ms(at).map(|m| (m + shift).div_euclid(DAY))
        } else {
            day_of(at)
        }
    };
    let deals = records.all(org, DEALS, &Map::new()).await?;
    let activities = records.all(org, ACTIVITIES, &Map::new()).await?;
    let mut happened: HashMap<String, (i64, usize)> = HashMap::new();
    for a in &activities {
        let of = |k: &str| text(&a.values, k).unwrap_or_default();
        let row = happened.entry(of("deal")).or_insert((i64::MIN, 0));
        let due = local_day(&of("dueAt"));
        if of("status") == "done" {
            let at = due.or_else(|| local_day(&a.updated_at)).unwrap_or(i64::MIN);
            row.0 = row.0.max(at.min(today));
        } else if of("kind") == "task" && due.is_some_and(|d| d < today) {
            row.1 += 1;
        }
    }
    let replied = replies(records, org).await?;
    let stage_names: HashMap<String, String> =
        records.choices(org, DEALS, "stage").into_iter().collect();

    let mut open: Vec<Open> = Vec::new();
    let mut owners: BTreeMap<String, (f64, usize, f64)> = BTreeMap::new();
    let mut months: BTreeMap<String, (f64, f64, usize)> = BTreeMap::new();
    let (mut won, mut lost) = (0.0, 0);
    for d in &deals {
        let of = |k: &str| text(&d.values, k).unwrap_or_default();
        let value = num(&d.values, "value").unwrap_or(0.0);
        let stage = of("stage");
        let owner = owners.entry(of("owner")).or_default();
        if stage == "won" {
            won += value;
            owner.0 += value;
            owner.1 += 1;
            continue;
        }
        if stage == "lost" {
            lost += 1;
            continue;
        }
        owner.2 += value;
        let chance = chance(&d.values);
        let weighted = value * chance / 100.0;
        let since = day_of(&of("stageSince")).or_else(|| local_day(&d.created_at));
        let (done, overdue) = happened.get(&d.id).copied().unwrap_or((i64::MIN, 0));
        let answer = ["lead", "person"]
            .iter()
            .filter_map(|k| replied.get(&of(k)))
            .max();
        let touch = done.max(answer.map_or(i64::MIN, |at| (at + shift).div_euclid(DAY)));
        let closes = day_of(&of("expectedClose"));
        let facts = Facts {
            chance,
            in_stage: (today - since.unwrap_or(today)).max(0),
            last_touch: (touch > i64::MIN).then(|| (today - touch).max(0)),
            overdue,
            replied: answer.is_some(),
            closes_in: closes.map(|c| c - today),
        };
        let month = if closes.is_some() {
            of("expectedClose").chars().take(7).collect()
        } else {
            String::new()
        };
        let row = months.entry(month).or_default();
        row.0 += value;
        row.1 += weighted;
        row.2 += 1;
        let (points, reasons) = score(&facts);
        let name = stage_names.get(&stage).cloned().unwrap_or(stage);
        open.push(Open {
            deal: d,
            value,
            in_stage: facts.in_stage,
            closes_in: facts.closes_in,
            json: json!({
                "id": d.id, "name": of("name"), "company": of("company"), "owner": of("owner"), "stage": name,
                "value": value, "chance": chance, "weighted": weighted, "expectedClose": of("expectedClose"),
                "inStage": facts.in_stage, "score": points, "reasons": reasons,
            }),
        });
    }
    open.sort_by_key(|o| {
        (
            std::cmp::Reverse(o.json["score"].as_i64()),
            o.deal.id.clone(),
        )
    });

    let mut top: Vec<(&String, &(f64, usize, f64))> = owners
        .iter()
        .filter(|(o, r)| !o.is_empty() && (r.1 > 0 || r.2 > 0.0))
        .collect();
    top.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(b.1.2.total_cmp(&a.1.2)));
    top.truncate(OWNERS);
    let hints = hints(&open, &top, &sources(records, org).await?);
    let sum = |f: fn(&(f64, f64, usize)) -> f64| months.values().map(f).sum::<f64>();
    Ok(json!({
        "totals": { "open": open.len(), "value": sum(|m| m.0), "weighted": sum(|m| m.1), "won": won, "lost": lost },
        "months": months.iter().map(|(m, r)| json!({ "month": m, "value": r.0, "weighted": r.1, "deals": r.2 })).collect::<Vec<_>>(),
        "owners": top.iter().map(|(o, r)| json!({ "owner": o, "won": r.0, "deals": r.1, "open": r.2 })).collect::<Vec<_>>(),
        "hints": hints,
        "deals": open.iter().take(LISTED).map(|o| &o.json).collect::<Vec<_>>(),
    }))
}

/// What stands out, in sentences. `value` lets the page show the money in its own way.
fn hints(
    open: &[Open],
    top: &[(&String, &(f64, usize, f64))],
    sources: &[(String, usize, usize)],
) -> Vec<Value> {
    let mut out = Vec::new();
    let mut say = |tone: &str, one: &str, many: &str, which: Vec<&Open>| {
        if !which.is_empty() {
            let n = which.len();
            let words = if n == 1 {
                one.to_owned()
            } else {
                format!("{n} {many}")
            };
            let ids: Vec<&str> = which.iter().take(20).map(|o| o.deal.id.as_str()).collect();
            let value: f64 = which.iter().map(|o| o.value).sum();
            out.push(json!({ "tone": tone, "text": words, "value": value, "deals": ids }));
        }
    };
    say(
        "warn",
        &format!("1 deal has not moved for {STUCK_DAYS} days"),
        &format!("deals have not moved for {STUCK_DAYS} days"),
        open.iter().filter(|o| o.in_stage >= STUCK_DAYS).collect(),
    );
    say(
        "bad",
        "1 open deal is past its close date",
        "open deals are past their close date",
        open.iter()
            .filter(|o| o.closes_in.is_some_and(|n| n < 0))
            .collect(),
    );
    say(
        "warn",
        "1 open deal has no close date",
        "open deals have no close date",
        open.iter().filter(|o| o.closes_in.is_none()).collect(),
    );
    if let Some(words) = best_source(sources) {
        out.push(json!({ "tone": "good", "text": words, "value": null, "deals": [] }));
    }
    if let Some((owner, row)) = top.first().filter(|(_, r)| r.1 > 0) {
        let deals = if row.1 == 1 {
            "1 deal".to_owned()
        } else {
            format!("{} deals", row.1)
        };
        out.push(json!({ "tone": "good", "text": format!("{owner} has won the most: {deals}"), "value": row.0, "deals": [] }));
    }
    out
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_score_says_what_it_is_made_of() {
        let good = Facts {
            chance: 70.0,
            in_stage: 3,
            last_touch: Some(1),
            overdue: 0,
            replied: true,
            closes_in: Some(20),
        };
        let (points, lines) = score(&good);
        assert_eq!((points, lines.len()), (91, 6));
        assert_eq!(lines[2]["text"], "Last activity 1 day ago");
        let slow = Facts {
            in_stage: 20,
            last_touch: Some(15),
            overdue: 1,
            closes_in: Some(120),
            ..good.clone()
        };
        assert_eq!(
            score(&Facts {
                replied: false,
                ..slow
            })
            .0,
            21 + 8 + 10 + 5
        );
        let dead = Facts {
            in_stage: 60,
            last_touch: Some(40),
            overdue: 2,
            closes_in: Some(-2),
            ..Facts::default()
        };
        let (points, lines) = score(&dead);
        assert_eq!(points, 0);
        assert_eq!(lines[5]["text"], "Close date passed 2 days ago");
        assert_eq!(score(&Facts::default()).1[2]["text"], "No activity yet");
    }

    #[test]
    fn the_chance_is_the_written_one_or_the_usual_one() {
        let of = |v: Value| chance(v.as_object().unwrap());
        assert_eq!(of(json!({ "stage": "won" })), 100.0);
        assert_eq!(of(json!({ "stage": "lost" })), 0.0);
        assert_eq!(of(json!({ "stage": "proposal" })), 40.0);
        assert_eq!(of(json!({ "stage": "negotiation" })), 70.0);
        assert_eq!(
            of(json!({ "stage": "proposal", "probability": 140 })),
            100.0
        );
    }

    #[test]
    fn a_source_stands_out_only_when_it_is_much_better() {
        let row = |n: &str, won, all| (n.to_owned(), won, all);
        let say = |rows: &[(String, usize, usize)]| best_source(rows).unwrap_or_default();
        assert_eq!(
            say(&[row("Referral", 6, 10), row("Website", 2, 10)]),
            "Referral converts 3 times better than the other sources (60% of its leads)."
        );
        assert!(say(&[row("Referral", 1, 10), row("Website", 0, 10)]).contains("No other source"));
        for none in [
            vec![],
            vec![row("Referral", 3, 10)],
            vec![row("A", 0, 9), row("B", 0, 9)],
            vec![row("A", 3, 10), row("B", 3, 10)],
        ] {
            assert_eq!(best_source(&none), None);
        }
    }
}
