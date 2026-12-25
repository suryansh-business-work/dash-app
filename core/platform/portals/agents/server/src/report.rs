//! What the bots did in a range of days: how many conversations they started and how those ended, per day and per bot,
//! what the model did, and how many people reached each step of one bot. Test runs are not counted.

use crate::bots;
use crate::flow::{Graph, Node};
use crate::store::{self, now_ms, text};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::ai::DEFAULT_OFFSET;
use portal_engine::calendar::{add_days, day_number, each_day};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

const DAY_MS: i64 = 86_400_000;
const MAX_DAYS: i64 = 366;

/// How runs end when the person did not go on.
pub const NO_ANSWER: &str = "No answer in time";
pub const NOT_UNDERSTOOD: &str = "No answer the bot understands";
pub const OPTED_OUT: &str = "The person opted out";
pub const HANDED_OVER: &str = "Given to a person";

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ReportInput {
    /// The first day, such as 2026-12-01 (30 days up to `to` when empty).
    pub from: String,
    /// The last day (today when empty); at most 366 days.
    pub to: String,
    /// Minutes the days are ahead of UTC (330: India, when empty).
    pub offset: Option<i32>,
    /// Only this bot (its id), with how many people reached each of its steps.
    pub bot: String,
}

/// The days of a report in milliseconds.
struct Range {
    from: String,
    to: String,
    offset: i64,
}

impl Range {
    fn of(input: &ReportInput) -> ApiResult<Self> {
        let offset = i64::from(input.offset.unwrap_or(DEFAULT_OFFSET));
        if !(-720..=840).contains(&offset) {
            return Err(ApiError::bad_request("offset must be -720 to 840 minutes."));
        }
        let today = store::iso(now_ms() + offset * 60_000).unwrap_or_default();
        let or = |given: &str, or: String| {
            if given.is_empty() {
                or
            } else {
                given.to_owned()
            }
        };
        let to = or(&input.to, today.chars().take(10).collect());
        let from = or(&input.from, add_days(&to, -29));
        let (Some(first), Some(last)) = (day_number(&from), day_number(&to)) else {
            return Err(ApiError::bad_request("Write days like 2026-12-31."));
        };
        if !(0..MAX_DAYS).contains(&(last - first)) {
            return Err(ApiError::bad_request(
                "Choose at most 366 days, the first one before the last.",
            ));
        }
        Ok(Self { from, to, offset })
    }

    fn filter(&self) -> Document {
        let start = |day: &str| day_number(day).unwrap_or(0) * DAY_MS - self.offset * 60_000;
        doc! { "$gte": start(&self.from), "$lt": start(&self.to) + DAY_MS }
    }
}

/// What became of a run in the words of the report.
fn outcome(status: &str, result: &str, quit: bool) -> &'static str {
    match (status, result) {
        ("failed", _) => "failed",
        ("cancelled", OPTED_OUT) | ("completed", NO_ANSWER | NOT_UNDERSTOOD) => "abandoned",
        ("cancelled", _) => "stopped",
        ("completed", HANDED_OVER) => "handover",
        ("completed", _) if quit => "abandoned",
        ("completed", _) => "completed",
        _ => "active",
    }
}

/// Runs counted by how they ended.
#[derive(Debug, Clone, Default)]
struct Count {
    by: BTreeMap<&'static str, i64>,
    ended: i64,
    ms: i64,
    steps: i64,
}

impl Count {
    fn add(&mut self, d: &Document) {
        let of = |k: &str| d.get(k).and_then(number).unwrap_or(0);
        let key = d.get_document("_id").cloned().unwrap_or_default();
        let part = |k: &str| key.get_str(k).unwrap_or_default();
        let how = outcome(
            part("status"),
            part("result"),
            key.get_bool("quit").unwrap_or(false),
        );
        *self.by.entry(how).or_default() += of("n");
        if how != "active" {
            self.ended += of("n");
            self.ms += of("ms");
            self.steps += of("steps");
        }
    }

    fn json(&self) -> Map<String, Value> {
        let of = |k: &str| self.by.get(k).copied().unwrap_or(0);
        let mut out = Map::new();
        out.insert("started".into(), json!(self.by.values().sum::<i64>()));
        for k in [
            "completed",
            "handover",
            "abandoned",
            "failed",
            "stopped",
            "active",
        ] {
            out.insert(k.into(), json!(of(k)));
        }
        // A bot that gave the chat to a person did what it was drawn for.
        let rate = percent(of("completed") + of("handover"), self.ended);
        out.insert("rate".into(), json!(rate));
        let each = |sum: i64| (self.ended > 0).then(|| sum / self.ended);
        out.insert("avgSeconds".into(), json!(each(self.ms / 1000)));
        out.insert("avgSteps".into(), json!(each(self.steps)));
        out
    }
}

fn number(b: &Bson) -> Option<i64> {
    match b {
        Bson::Int32(n) => Some(i64::from(*n)),
        Bson::Int64(n) => Some(*n),
        _ => None,
    }
}

/// With one decimal; nothing of nothing is no share.
fn percent(part: i64, of: i64) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    (of > 0).then(|| (part as f64 * 1000.0 / of as f64).round() / 10.0)
}

async fn grouped(
    records: &Records,
    coll: &str,
    steps: Vec<Document>,
) -> Result<Vec<Document>, mongodb::error::Error> {
    let coll = records.db.collection::<Document>(coll);
    coll.aggregate(steps).await?.try_collect().await
}

/// How many different values a field has, for each `by`.
async fn different(
    records: &Records,
    filter: &Document,
    by: Bson,
    field: &str,
) -> Result<HashMap<String, i64>, mongodb::error::Error> {
    let rows = grouped(
        records,
        store::RUNS,
        vec![
            doc! { "$match": filter.clone() },
            doc! { "$group": { "_id": { "by": by, "one": field } } },
            doc! { "$group": { "_id": "$_id.by", "n": { "$sum": 1 } } },
        ],
    )
    .await?;
    Ok(rows
        .iter()
        .map(|d| {
            let of = d.get_str("_id").unwrap_or_default().to_owned();
            (of, d.get("n").and_then(number).unwrap_or(0))
        })
        .collect())
}

/// The steps in the order people walk them, those nothing leads to last.
fn walked(graph: &Graph) -> Vec<&Node> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut queue: VecDeque<&Node> = graph.trigger().into_iter().collect();
    queue.extend(graph.nodes.iter().filter(|n| n.kind == "trigger"));
    while let Some(n) = queue.pop_front() {
        if !seen.insert(n.id.as_str()) {
            continue;
        }
        out.push(n);
        let ways = graph.edges.iter().filter(|e| e.from == n.id);
        queue.extend(ways.filter_map(|e| graph.node(&e.to)));
    }
    out.extend(graph.nodes.iter().filter(|n| !seen.contains(n.id.as_str())));
    out
}

/// How many people reached each step of a bot, and how many of its runs were left there.
async fn funnel(records: &Records, org: &str, bot: &str, runs: &Document) -> ApiResult<Vec<Value>> {
    let reached = grouped(
        records,
        store::RUNS,
        vec![
            doc! { "$match": runs.clone() },
            doc! { "$unwind": "$seen" },
            doc! { "$group": { "_id": { "step": "$seen", "phone": "$phone" }, "n": { "$sum": 1 } } },
            doc! { "$group": { "_id": "$_id.step", "people": { "$sum": 1 }, "runs": { "$sum": "$n" } } },
        ],
    )
    .await?;
    let left = grouped(
        records,
        store::RUNS,
        vec![
            doc! { "$match": runs.clone() },
            doc! { "$group": {
                "_id": { "step": "$node", "status": "$status", "result": "$result", "quit": "$quit" }, "n": { "$sum": 1 },
            } },
        ],
    )
    .await?;
    let mut lost: HashMap<String, i64> = HashMap::new();
    for d in &left {
        let mut c = Count::default();
        c.add(d);
        let step = d
            .get_document("_id")
            .ok()
            .and_then(|k| k.get_str("step").ok());
        *lost.entry(step.unwrap_or_default().to_owned()).or_default() +=
            c.by.get("abandoned").copied().unwrap_or(0) + c.by.get("failed").copied().unwrap_or(0);
    }
    let graph = store::graph(records, org, bot).await?;
    Ok(walked(&graph)
        .into_iter()
        .map(|n| {
            let row = reached.iter().find(|d| d.get_str("_id") == Ok(&n.id));
            let of = |k: &str| row.and_then(|d| d.get(k)).and_then(number).unwrap_or(0);
            json!({ "node": n, "people": of("people"), "runs": of("runs"), "left": lost.get(&n.id).copied().unwrap_or(0) })
        })
        .collect())
}

/// What the model did in the AI steps.
async fn ai(records: &Records, filter: Document) -> ApiResult<Value> {
    let rows = grouped(
        records,
        store::AI,
        vec![
            doc! { "$match": filter },
            doc! { "$group": {
                "_id": Bson::Null, "calls": { "$sum": 1 }, "failed": { "$sum": { "$cond": ["$ok", 0, 1] } },
                "ms": { "$sum": "$ms" }, "tokens": { "$sum": "$tokens" },
            } },
        ],
    )
    .await?;
    let of = |k: &str| {
        rows.first()
            .and_then(|d| d.get(k))
            .and_then(number)
            .unwrap_or(0)
    };
    let calls = of("calls");
    let avg = (calls > 0).then(|| of("ms") / calls);
    Ok(json!({ "calls": calls, "failed": of("failed"), "avgMs": avg, "tokens": of("tokens") }))
}

pub async fn read(records: &Records, org: &str, input: &ReportInput) -> ApiResult<Value> {
    let range = Range::of(input)?;
    let mut runs = doc! { "orgId": org, "startedAt": range.filter(), "test": { "$ne": true } };
    let mut calls = doc! { "orgId": org, "at": range.filter(), "test": { "$ne": true } };
    if !input.bot.is_empty() {
        bots::one(records, org, &input.bot).await?;
        runs.insert("bot", &input.bot);
        calls.insert("bot", &input.bot);
    }
    let day = doc! { "$dateToString": {
        "format": "%Y-%m-%d", "date": { "$toDate": { "$add": ["$startedAt", range.offset * 60_000] } },
    } };
    let rows = grouped(
        records,
        store::RUNS,
        vec![
            doc! { "$match": runs.clone() },
            doc! { "$group": {
                "_id": { "bot": "$bot", "day": day, "status": "$status", "result": "$result", "quit": "$quit" },
                "n": { "$sum": 1 }, "steps": { "$sum": "$steps" }, "name": { "$last": "$botName" },
                "ms": { "$sum": { "$max": [0, { "$subtract": ["$endedAt", "$startedAt"] }] } },
            } },
        ],
    )
    .await?;
    let mut all = Count::default();
    let mut days: BTreeMap<String, Count> = each_day(&range.from, &range.to)
        .into_iter()
        .map(|d| (d, Count::default()))
        .collect();
    let mut each: BTreeMap<String, (String, Count)> = BTreeMap::new();
    for d in &rows {
        let key = d.get_document("_id").cloned().unwrap_or_default();
        let part = |k: &str| key.get_str(k).unwrap_or_default().to_owned();
        all.add(d);
        days.entry(part("day")).or_default().add(d);
        let bot = each.entry(part("bot")).or_default();
        d.get_str("name").unwrap_or_default().clone_into(&mut bot.0);
        bot.1.add(d);
    }
    let whole =
        async |field: &str| different(records, &runs, Bson::String(String::new()), field).await;
    let (people, chats) = (whole("$phone").await?, whole("$chat").await?);
    let theirs = different(records, &runs, "$bot".into(), "$phone").await?;
    let named = records.all(org, "bots", &Map::new()).await?;
    let mut bots: Vec<Value> = each
        .iter()
        .map(|(id, (name, count))| {
            // The name it has now; a deleted bot keeps the one it had.
            let now = named.iter().find(|b| b.id == *id);
            let mut row = count.json();
            row.insert("id".into(), json!(id));
            row.insert(
                "name".into(),
                json!(now.map_or(name.as_str(), |b| text(&b.values, "name"))),
            );
            row.insert("people".into(), json!(theirs.get(id).copied().unwrap_or(0)));
            Value::Object(row)
        })
        .collect();
    bots.sort_by_key(|b| std::cmp::Reverse(b["started"].as_i64()));
    let mut totals = all.json();
    let one = |m: &HashMap<String, i64>| json!(m.values().sum::<i64>());
    totals.insert("people".into(), one(&people));
    totals.insert("chats".into(), one(&chats));
    let days: Vec<Value> = days
        .iter()
        .map(|(day, count)| {
            let mut row = count.json();
            row.insert("date".into(), json!(day));
            Value::Object(row)
        })
        .collect();
    let steps = if input.bot.is_empty() {
        Value::Null
    } else {
        json!(funnel(records, org, &input.bot, &runs).await?)
    };
    Ok(json!({
        "from": range.from, "to": range.to, "totals": totals, "days": days, "bots": bots, "ai": ai(records, calls).await?,
        "steps": steps,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_end_in_six_ways() {
        for (status, result, quit, want) in [
            ("completed", "Finished", false, "completed"),
            ("completed", "Finished", true, "abandoned"),
            ("completed", NO_ANSWER, true, "abandoned"),
            ("completed", NOT_UNDERSTOOD, false, "abandoned"),
            ("completed", HANDED_OVER, true, "handover"),
            ("cancelled", OPTED_OUT, false, "abandoned"),
            ("cancelled", "Stopped by a person", false, "stopped"),
            ("failed", "", false, "failed"),
            ("waiting-reply", "", false, "active"),
        ] {
            assert_eq!(outcome(status, result, quit), want, "{status} {result}");
        }
    }

    #[test]
    fn days_are_checked() {
        let range = |from: &str, to: &str, offset: i32| {
            Range::of(&ReportInput {
                from: from.into(),
                to: to.into(),
                offset: Some(offset),
                bot: String::new(),
            })
        };
        let day = range("2026-12-01", "2026-12-01", 60).unwrap().filter();
        let length = day.get_i64("$lt").unwrap() - day.get_i64("$gte").unwrap();
        assert_eq!(length, DAY_MS);
        assert_eq!(range("", "2026-12-30", 0).unwrap().from, "2026-12-01");
        for (from, to, offset) in [
            ("soon", "", 0),
            ("2026-12-02", "2026-12-01", 0),
            ("2025-01-01", "2026-12-01", 0),
            ("", "", 5000),
        ] {
            assert!(range(from, to, offset).is_err(), "{from} {to}");
        }
    }
}
