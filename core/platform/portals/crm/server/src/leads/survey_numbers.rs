//! What the open survey links brought in, in numbers: the dashboard over every survey and the insights of one. A
//! period counts the visits that began in it. A rate is a fraction of the step before, and `null` while that step is
//! empty: nothing of nothing is not 0%.

use crate::leads::comms::s;
use crate::leads::insights::{self, Window};
use crate::leads::open_surveys::{self as open, VISITS, last_answered};
use crate::leads::surveys::{self, NPS_MAX, Question, SURVEYS};
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Visits one report reads; past it the report says that it is partial.
const MOST: i64 = 50_000;
const TEXTS: usize = 5;
const SOURCES: usize = 12;

/// The period of a report.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Period {
    /// today, week, month, year, all or custom (with `from` and `to`).
    pub range: String,
    /// The first day (YYYY-MM-DD), for a custom range.
    pub from: String,
    /// The last day, for a custom range.
    pub to: String,
    /// Minutes the reader's clock is ahead of UTC.
    pub utc_offset: Option<i32>,
}

impl Period {
    fn offset(&self) -> i32 {
        self.utc_offset.unwrap_or(0)
    }

    fn window(&self, now: i64) -> ApiResult<Window> {
        insights::range_window(&self.range, &self.from, &self.to, now, self.offset())
            .map_err(|e| ApiError::bad_request(e.into_values().collect::<Vec<_>>().join(" ")))
    }
}

/// One visit, as far as the numbers need it.
#[derive(Debug, Clone, Default)]
struct Visit {
    survey: String,
    source: String,
    device: String,
    stage: String,
    seen: i64,
    started: Option<i64>,
    submitted: Option<i64>,
    verified: bool,
    answers: Map<String, Value>,
}

impl Visit {
    fn of(d: &Document) -> Self {
        let at = |k: &str| d.get_datetime(k).ok().map(|t| t.timestamp_millis());
        Self {
            survey: s(d, "survey"),
            source: s(d, "source"),
            device: s(d, "device"),
            stage: s(d, "stage"),
            seen: at("seenAt").unwrap_or_default(),
            started: at("startedAt"),
            submitted: at("submittedAt"),
            verified: at("verifiedAt").is_some(),
            answers: open::answers_of(d),
        }
    }

    fn done(&self) -> bool {
        self.stage == "done"
    }
}

async fn visits(
    records: &Records,
    org: &str,
    survey: Option<&str>,
    w: Window,
) -> ApiResult<(Vec<Visit>, bool)> {
    let mut by = doc! { "org": org };
    if let Some(id) = survey {
        by.insert("survey", id);
    }
    let mut at = Document::new();
    if let Some(from) = w.from {
        at.insert("$gte", DateTime::from_millis(from));
    }
    if let Some(to) = w.to {
        at.insert("$lt", DateTime::from_millis(to));
    }
    if !at.is_empty() {
        by.insert("seenAt", at);
    }
    // The dashboard never looks at an answer, so it does not read them.
    let without = if survey.is_some() {
        doc! { "key": 0 }
    } else {
        doc! { "key": 0, "answers": 0 }
    };
    let rows: Vec<Document> = store::coll(&records.db, VISITS)
        .find(by)
        .projection(without)
        .sort(doc! { "seenAt": -1 })
        .limit(MOST)
        .await?
        .try_collect()
        .await?;
    let partial = i64::try_from(rows.len()).unwrap_or(MOST) == MOST;
    Ok((rows.iter().map(Visit::of).collect(), partial))
}

#[allow(clippy::cast_precision_loss)]
fn rate(part: usize, of: usize) -> Option<f64> {
    (of > 0).then_some(part as f64 / of as f64)
}

#[allow(clippy::cast_precision_loss)]
fn average(numbers: &[i64]) -> Option<f64> {
    (!numbers.is_empty()).then(|| numbers.iter().sum::<i64>() as f64 / numbers.len() as f64)
}

/// The funnel of some visits: seen, started, sent, done, and how long it took.
fn totals<'a>(list: impl Iterator<Item = &'a Visit>) -> Value {
    let (mut views, mut starts, mut sent, mut done, mut verified) = (0, 0, 0, 0, 0);
    let mut took = Vec::new();
    for v in list {
        views += 1;
        starts += usize::from(v.started.is_some());
        sent += usize::from(v.submitted.is_some());
        done += usize::from(v.done());
        verified += usize::from(v.verified);
        if let (true, Some(a), Some(b)) = (v.done(), v.started, v.submitted) {
            took.push((b - a).max(0) / 1000);
        }
    }
    json!({
        "views": views, "starts": starts, "sent": sent, "completions": done, "verified": verified, "waiting": sent - done,
        "startRate": rate(starts, views), "completionRate": rate(done, starts), "averageSeconds": average(&took),
    })
}

fn grouped(list: &[Visit], key: impl Fn(&Visit) -> &str, most: usize) -> Vec<Value> {
    let mut by: BTreeMap<&str, [usize; 2]> = BTreeMap::new();
    for v in list {
        let n = by.entry(key(v)).or_default();
        n[0] += 1;
        n[1] += usize::from(v.done());
    }
    let mut rows: Vec<(&str, [usize; 2])> = by.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    rows.truncate(most);
    rows.iter()
        .map(|(key, n)| json!({ "key": key, "views": n[0], "completions": n[1] }))
        .collect()
}

/// Views, starts and answers per day, week or month, with the empty ones in between.
fn trend(list: &[Visit], w: Window, now: i64, offset: i32) -> Value {
    let first = w.from.or_else(|| list.iter().map(|v| v.seen).min());
    let Some(first) = first else {
        return json!({ "bucket": "DAY", "points": [] });
    };
    let last = w.to.map_or(now, |t| t - 1).min(now).max(first);
    let bucket = insights::bucket_for(first, last);
    let day = |ms: i64| insights::local_day(ms, offset);
    let mut by: BTreeMap<String, [usize; 3]> =
        insights::period_keys(&day(first), &day(last), bucket)
            .into_iter()
            .map(|k| (k, [0; 3]))
            .collect();
    for v in list {
        if let Some(n) = by.get_mut(&insights::period_of(&day(v.seen), bucket)) {
            n[0] += 1;
            n[1] += usize::from(v.started.is_some());
            n[2] += usize::from(v.done());
        }
    }
    let points: Vec<Value> = by
        .iter()
        .map(|(k, n)| json!({ "period": k, "views": n[0], "starts": n[1], "completions": n[2] }))
        .collect();
    json!({ "bucket": bucket, "points": points })
}

/// What the finished responses say to one question.
#[allow(clippy::cast_precision_loss)]
fn question(q: &Question, done: &[&Visit]) -> Value {
    let given: Vec<&Value> = done.iter().filter_map(|v| v.answers.get(&q.qid)).collect();
    let offered = surveys::options_of(q);
    let mut out = json!({
        "qid": q.qid, "type": q.kind, "scale": if q.kind == "RATING" { json!(offered.len()) } else { Value::Null }, "label": q.label, "multi": q.multi, "answered": given.len(), "skipped": done.len() - given.len(),
        "options": [], "average": null, "nps": null, "texts": [],
    });
    if offered.is_empty() {
        let texts: Vec<String> = given
            .iter()
            .take(TEXTS)
            .map(|a| open::answer_text(a))
            .collect();
        out["texts"] = json!(texts);
        if q.kind == "NUMBER" {
            let given: Vec<f64> = given
                .iter()
                .filter_map(|a| a.as_str()?.parse().ok())
                .collect();
            let mean = given.iter().sum::<f64>() / given.len() as f64;
            out["average"] = json!((!given.is_empty()).then_some(mean));
        }
        return out;
    }
    let picked = |o: &str| {
        let has = |a: &&&Value| match a {
            Value::Array(list) => list.iter().any(|x| x == o),
            one => one.as_str() == Some(o),
        };
        given.iter().filter(has).count()
    };
    let options: Vec<Value> = offered
        .iter()
        .map(|o| {
            let n = picked(o);
            json!({ "label": o, "count": n, "share": rate(n, given.len()) })
        })
        .collect();
    out["options"] = json!(options);
    let numbers: Vec<i64> = given
        .iter()
        .filter_map(|a| a.as_str()?.parse().ok())
        .collect();
    match q.kind.as_str() {
        "RATING" => out["average"] = json!(average(&numbers)),
        "NPS" if !numbers.is_empty() => {
            let fans = numbers.iter().filter(|n| **n >= NPS_MAX - 1).count();
            let against = numbers.iter().filter(|n| **n <= 6).count();
            let score = (fans as f64 - against as f64) / numbers.len() as f64 * 100.0;
            out["average"] = json!(average(&numbers));
            out["nps"] = json!({
                "score": score.round(), "promoters": fans, "detractors": against, "passives": numbers.len() - fans - against,
            });
        }
        _ => {}
    }
    out
}

/// Where people who began and did not finish gave their last answer.
fn stopped(questions: &[Question], list: &[Visit]) -> Vec<Value> {
    let left: Vec<&Visit> = list.iter().filter(|v| v.stage == "started").collect();
    questions
        .iter()
        .filter(|q| q.kind != "SECTION")
        .filter_map(|q| {
            let here = |v: &&&Visit| {
                last_answered(questions, &v.answers).is_some_and(|last| last.qid == q.qid)
            };
            let n = left.iter().filter(here).count();
            (n > 0).then(|| json!({ "qid": q.qid, "label": q.label, "count": n }))
        })
        .collect()
}

fn frame(p: &Period, w: Window, now: i64, partial: bool) -> Value {
    json!({
        "range": if p.range.is_empty() { "all" } else { &p.range }, "from": w.from.map(insights::iso),
        "to": w.to.map(insights::iso), "generatedAt": insights::iso(now), "partial": partial, "most": MOST,
    })
}

/// Every survey with an open link, now or before: what it brought in during the period.
pub async fn dashboard(records: &Records, org: &str, p: &Period) -> ApiResult<Value> {
    let now = store::now_ms();
    let w = p.window(now)?;
    let (list, partial) = visits(records, org, None, w).await?;
    let docs: Vec<Document> = store::coll(&records.db, SURVEYS)
        .find(doc! { "org": org })
        .sort(doc! { "title": 1 })
        .await?
        .try_collect()
        .await?;
    let mut states: BTreeMap<String, usize> = BTreeMap::new();
    let mut rows: Vec<(u64, Value)> = Vec::new();
    for d in &docs {
        let share = open::share_view(d);
        let state = share["state"].as_str().unwrap_or_default().to_owned();
        *states.entry(state).or_default() += 1;
        let id = s(d, "_id");
        let t = totals(list.iter().filter(|v| v.survey == id));
        let done = t["completions"].as_u64().unwrap_or_default();
        rows.push((
            done,
            json!({ "id": id, "title": s(d, "title"), "state": share["state"], "mode": share["mode"], "totals": t }),
        ));
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.0));
    let mut out = frame(p, w, now, partial);
    let n = |k: &str| states.get(k).copied().unwrap_or_default();
    out["totals"] = totals(list.iter());
    out["states"] = json!({ "live": n("live"), "closed": n("closed"), "none": n("none") });
    out["surveys"] = rows.into_iter().map(|(_, row)| row).collect();
    out["sources"] = json!(grouped(&list, |v| &v.source, SOURCES));
    out["devices"] = json!(grouped(&list, |v| &v.device, SOURCES));
    out["trend"] = trend(&list, w, now, p.offset());
    Ok(out)
}

/// One survey: the funnel, where people stop, and what they answered to every question.
pub async fn one(records: &Records, org: &str, survey: &str, p: &Period) -> ApiResult<Value> {
    let now = store::now_ms();
    let w = p.window(now)?;
    let d = surveys::survey_doc(records, org, survey).await?;
    let questions = surveys::questions_of(&d);
    let (list, partial) = visits(records, org, Some(survey), w).await?;
    let done: Vec<&Visit> = list.iter().filter(|v| v.done()).collect();
    let mut out = frame(p, w, now, partial);
    out["survey"] = surveys::survey_view(&d);
    out["totals"] = totals(list.iter());
    out["sources"] = json!(grouped(&list, |v| &v.source, SOURCES));
    out["devices"] = json!(grouped(&list, |v| &v.device, SOURCES));
    out["trend"] = trend(&list, w, now, p.offset());
    out["stopped"] = json!(stopped(&questions, &list));
    out["questions"] = questions
        .iter()
        .filter(|q| q.kind != "SECTION")
        .map(|q| question(q, &done))
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(qid: &str, kind: &str, options: &[&str], multi: bool) -> Question {
        Question {
            qid: qid.into(),
            kind: kind.into(),
            label: qid.to_uppercase(),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            multi,
            ..Question::default()
        }
    }

    fn visit(stage: &str, seen: i64, took: Option<i64>, answers: Value) -> Visit {
        Visit {
            stage: stage.into(),
            seen,
            started: (stage != "seen").then_some(seen),
            submitted: took.map(|t| seen + t * 1000),
            answers: answers.as_object().cloned().unwrap_or_default(),
            ..Visit::default()
        }
    }

    #[test]
    fn a_rate_of_nothing_is_not_zero() {
        let t = totals([].iter());
        assert_eq!(t["views"], 0);
        assert!(
            t["startRate"].is_null()
                && t["completionRate"].is_null()
                && t["averageSeconds"].is_null()
        );
        let list = [
            visit("seen", 0, None, json!({})),
            visit("started", 0, None, json!({ "a": "x" })),
            visit("waiting", 0, Some(5), json!({ "a": "x" })),
            visit("done", 0, Some(30), json!({ "a": "x" })),
        ];
        let t = totals(list.iter());
        assert_eq!(
            (&t["views"], &t["starts"], &t["sent"], &t["waiting"]),
            (&json!(4), &json!(3), &json!(2), &json!(1))
        );
        assert_eq!(t["startRate"], 0.75);
        assert_eq!(t["averageSeconds"], 30.0, "only finished ones have a time");
    }

    #[test]
    fn questions_add_up_by_their_kind() {
        let list = [
            visit(
                "done",
                0,
                Some(1),
                json!({ "pick": ["a", "b"], "stars": "4", "nps": "10", "say": "Good" }),
            ),
            visit(
                "done",
                0,
                Some(1),
                json!({ "pick": ["b"], "stars": "5", "nps": "8" }),
            ),
            visit("done", 0, Some(1), json!({ "nps": "3" })),
        ];
        let done: Vec<&Visit> = list.iter().collect();
        let pick = question(&q("pick", "MCQ", &["a", "b", "c"], true), &done);
        assert_eq!(
            (&pick["answered"], &pick["skipped"]),
            (&json!(2), &json!(1))
        );
        assert_eq!(
            pick["options"][1],
            json!({ "label": "b", "count": 2, "share": 1.0 })
        );
        assert_eq!(pick["options"][2]["share"], 0.0);
        assert!(pick["average"].is_null());
        let stars = question(&q("stars", "RATING", &[], false), &done);
        assert_eq!(stars["average"], 4.5);
        assert_eq!(stars["options"].as_array().unwrap().len(), 5);
        let nps = question(&q("nps", "NPS", &[], false), &done);
        assert_eq!(
            nps["nps"],
            json!({ "score": 0.0, "promoters": 1, "passives": 1, "detractors": 1 })
        );
        assert_eq!(nps["options"].as_array().unwrap().len(), 11);
        assert!(question(&q("other", "NPS", &[], false), &done)["nps"].is_null());
        let say = question(&q("say", "TEXT", &[], false), &done);
        assert_eq!(say["texts"], json!(["Good"]));
    }

    #[test]
    fn it_shows_where_people_stop() {
        let questions = [
            q("s", "SECTION", &[], false),
            q("a", "TEXT", &[], false),
            q("b", "TEXT", &[], false),
        ];
        let list = [
            visit("started", 0, None, json!({ "a": "x" })),
            visit("started", 0, None, json!({ "a": "x", "b": "y" })),
            visit("started", 0, None, json!({ "a": "z" })),
            visit("done", 0, Some(1), json!({ "a": "x" })),
        ];
        assert_eq!(
            stopped(&questions, &list),
            vec![
                json!({ "qid": "a", "label": "A", "count": 2 }),
                json!({ "qid": "b", "label": "B", "count": 1 })
            ]
        );
    }

    #[test]
    fn the_trend_has_no_holes_and_follows_the_readers_day() {
        let day = 86_400_000;
        let list = [
            visit("done", 10 * day + 1, Some(1), json!({})),
            visit("seen", 12 * day + day - 60_000, None, json!({})),
        ];
        let t = trend(&list, Window::default(), 12 * day + day, 0);
        assert_eq!(t["bucket"], "DAY");
        let points = t["points"].as_array().unwrap();
        assert_eq!(points.len(), 4);
        assert_eq!(
            points[0],
            json!({ "period": "1970-01-11", "views": 1, "starts": 1, "completions": 1 })
        );
        assert_eq!(points[1]["views"], 0);
        assert_eq!(points[2]["views"], 1);
        let ahead = trend(&list, Window::default(), 13 * day, 330);
        assert_eq!(
            ahead["points"][3]["views"], 1,
            "past midnight for a reader in the east"
        );
        assert_eq!(trend(&[], Window::default(), day, 0)["points"], json!([]));
    }
}
