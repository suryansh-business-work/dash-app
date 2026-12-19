//! Where visitors come from: sessions grouped by channel, source, campaign, page, country and device, with the goals
//! and the value each group brought. A person counts once in a group and once in the totals, however many sessions
//! they made. A goal is credited to the session it happened in, or to the person's first session ever.

use crate::boards::num;
use crate::business::{Tile, tile};
use crate::period::{Window, bucket_of_day, day_key, pct, rate};
use crate::product::{self, Sess, actor_of, average_of};
use crate::store::{self, EVENTS, MAX_ROWS, Narrow, SESSIONS};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// What a filter calls sessions that never told.
pub const NOT_KNOWN: &str = "(none)";
/// The rows each grouping answers.
const MAX_GROUPS: usize = 100;

/// What sessions can be grouped and filtered by: its name, and the session's field.
pub const DIMENSIONS: [(&str, &str); 13] = [
    ("channel", "channel"),
    ("source", "source"),
    ("medium", "medium"),
    ("campaign", "campaign"),
    ("term", "term"),
    ("content", "content"),
    ("referrer", "referrer"),
    ("landing", "landing"),
    ("country", "country"),
    ("language", "language"),
    ("browser", "browser"),
    ("os", "os"),
    ("device", "deviceType"),
];

fn value_of<'a>(s: &'a Sess, dimension: &str) -> &'a str {
    match dimension {
        "channel" => &s.visit.channel,
        "source" => &s.visit.source,
        "medium" => &s.visit.medium,
        "campaign" => &s.visit.campaign,
        "term" => &s.visit.term,
        "content" => &s.visit.content,
        "referrer" => &s.visit.referrer,
        "landing" => &s.visit.landing,
        "country" => &s.visit.country,
        "language" => &s.visit.language,
        "browser" => &s.visit.browser,
        "os" => &s.visit.os,
        _ => &s.device_type,
    }
}

/// One value per dimension the report is narrowed to.
pub type Filters = BTreeMap<String, String>;

pub fn check_filters(filters: &Filters) -> ApiResult<()> {
    for (k, v) in filters {
        if !DIMENSIONS.iter().any(|(d, _)| d == k) {
            let names = DIMENSIONS.map(|(d, _)| d).join(", ");
            return Err(ApiError::bad_request(format!("Filter by one of: {names}.")));
        }
        if v.is_empty() || v.chars().count() > 600 {
            return Err(ApiError::bad_request(format!("Choose a value for {k}.")));
        }
    }
    Ok(())
}

fn filter_doc(filters: &Filters) -> Document {
    let mut f = Document::new();
    for (name, field) in DIMENSIONS {
        match filters.get(name).map(String::as_str) {
            None => {}
            Some(NOT_KNOWN) => {
                f.insert(field, doc! { "$in": ["", Bson::Null] });
            }
            Some(v) => {
                f.insert(field, v);
            }
        }
    }
    f
}

fn matches(s: &Sess, filters: &Filters) -> bool {
    filters.iter().all(|(k, want)| match value_of(s, k) {
        "" => want == NOT_KNOWN,
        v => v == want,
    })
}

/// A goal reached, and the session it is credited to.
#[derive(Debug, Clone)]
pub struct Goal {
    pub actor: String,
    pub value: f64,
    pub credited: Sess,
}

/// One group of sessions.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// "" for sessions that never told.
    pub key: String,
    pub visitors: usize,
    pub sessions: i64,
    /// Its part of all sessions, %.
    pub share: f64,
    pub bounce_rate: Option<f64>,
    pub avg_time_ms: Option<i64>,
    pub goals: i64,
    /// People who reached a goal, %; None when goals are credited to first visits, which may lie before the period.
    pub goal_rate: Option<f64>,
    pub value: f64,
}

#[derive(Default)]
struct Sums<'a> {
    people: HashSet<&'a str>,
    sessions: i64,
    bounces: i64,
    time: i64,
    goals: i64,
    reached: HashSet<&'a str>,
    value: f64,
}

/// The groups of one dimension, the most visitors first.
fn groups(
    dimension: &str,
    sessions: &[(Sess, String)],
    goals: &[Goal],
    first_touch: bool,
) -> Vec<Group> {
    let mut by: HashMap<&str, Sums<'_>> = HashMap::new();
    for (s, actor) in sessions {
        let g = by.entry(value_of(s, dimension)).or_default();
        g.people.insert(actor);
        g.sessions += 1;
        g.bounces += i64::from(s.screen_views <= 1);
        g.time += s.time();
    }
    for goal in goals {
        let g = by.entry(value_of(&goal.credited, dimension)).or_default();
        g.goals += 1;
        g.reached.insert(&goal.actor);
        g.value += goal.value;
    }
    let mut out: Vec<Group> = by
        .into_iter()
        .map(|(key, g)| Group {
            key: key.to_owned(),
            visitors: g.people.len(),
            sessions: g.sessions,
            share: pct(g.sessions as f64, sessions.len() as f64),
            bounce_rate: rate(g.bounces as f64, g.sessions as f64),
            avg_time_ms: average_of(g.time, g.sessions),
            goals: g.goals,
            goal_rate: if first_touch {
                None
            } else {
                rate(g.reached.len() as f64, g.people.len() as f64)
            },
            value: g.value,
        })
        .collect();
    out.sort_by(|a, b| {
        (b.visitors, b.goals)
            .cmp(&(a.visitors, a.goals))
            .then(a.key.cmp(&b.key))
    });
    out.truncate(MAX_GROUPS);
    out
}

/// The money an event carries: its `value`, else `amount`, else `total` property.
fn money_of(d: &Document) -> f64 {
    let Ok(p) = d.get_document("properties") else {
        return 0.0;
    };
    let plain: Map<String, Value> = match Bson::Document(p.clone()).into_relaxed_extjson() {
        Value::Object(m) => m,
        _ => return 0.0,
    };
    ["value", "amount", "total"]
        .iter()
        .find_map(|k| num(&plain, k))
        .unwrap_or(0.0)
}

/// One period's sessions with their people, and its goals with the sessions they are credited to.
pub struct Read {
    pub sessions: Vec<(Sess, String)>,
    pub goals: Vec<Goal>,
    truncated: bool,
}

async fn sessions_where(
    db: &Database,
    org: &str,
    filter: Document,
) -> Result<Vec<Sess>, mongodb::error::Error> {
    let mut f = doc! { "orgId": org };
    f.extend(filter);
    let rows: Vec<Document> = store::coll(db, SESSIONS)
        .find(f)
        .limit(MAX_ROWS)
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(store::sess_of).collect())
}

/// The first session ever of each of these people, over every device they signed in on.
async fn first_sessions(
    db: &Database,
    org: &str,
    people: &HashSet<String>,
) -> Result<HashMap<String, Sess>, mongodb::error::Error> {
    let (visitors, users): (Vec<&String>, Vec<&String>) =
        people.iter().partition(|a| product::is_visitor(a));
    let signed = sessions_where(db, org, doc! { "userId": { "$in": users } }).await?;
    let devices: HashSet<String> = signed
        .iter()
        .map(|s| s.device.clone())
        .chain(visitors.iter().map(|v| v[2..].to_owned()))
        .collect();
    let devices: Vec<String> = devices.into_iter().collect();
    let anonymous = sessions_where(
        db,
        org,
        doc! { "deviceId": { "$in": &devices }, "userId": Bson::Null },
    )
    .await?;
    let owners = store::device_owners(db, org, &devices).await?;
    let mut first: HashMap<String, Sess> = HashMap::new();
    for s in signed.into_iter().chain(anonymous) {
        let who = actor_of(s.user.as_deref(), &s.device, &owners);
        if first.get(&who).is_none_or(|f| s.started < f.started) {
            first.insert(who, s);
        }
    }
    Ok(first)
}

pub async fn read(
    db: &Database,
    org: &str,
    (from, to): (i64, i64),
    ask: &Ask<'_>,
) -> Result<Read, mongodb::error::Error> {
    let (sessions, capped) =
        store::sessions_between(db, org, from, to, ask.narrow, filter_doc(ask.filters)).await?;
    let owners = store::session_owners(db, org, &sessions).await?;
    let sessions: Vec<(Sess, String)> = sessions
        .into_iter()
        .map(|s| {
            let who = actor_of(s.user.as_deref(), &s.device, &owners);
            (s, who)
        })
        .collect();

    let mut f = doc! { "orgId": org, "eventName": { "$in": ask.goal_events },
    "occurredAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    if let Some(p) = &ask.narrow.platform {
        f.insert("platform", p);
    }
    let reached: Vec<Document> = store::coll(db, EVENTS)
        .find(f)
        .projection(
            doc! { "userId": 1, "deviceId": 1, "sessionId": 1, "eventName": 1, "properties": 1 },
        )
        .limit(MAX_ROWS)
        .await?
        .try_collect()
        .await?;
    let evs: Vec<product::Ev> = reached.iter().map(store::ev_of).collect();
    let goal_owners = store::owners_for(db, org, &evs).await?;
    let mut by_id: HashMap<String, Sess> = sessions
        .iter()
        .map(|(s, _)| (s.id.clone(), s.clone()))
        .collect();
    let first = if ask.first_touch {
        let people = evs
            .iter()
            .map(|e| product::actor(e, &goal_owners))
            .collect();
        first_sessions(db, org, &people).await?
    } else {
        // A visit begun just before the period may reach its goal inside it.
        let earlier: Vec<&str> = evs
            .iter()
            .map(|e| e.session.as_str())
            .filter(|s| !by_id.contains_key(*s))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        for s in sessions_where(db, org, doc! { "sessionId": { "$in": earlier } }).await? {
            by_id.insert(s.id.clone(), s);
        }
        HashMap::new()
    };
    let goals = evs
        .iter()
        .zip(&reached)
        .filter_map(|(e, d)| {
            let actor = product::actor(e, &goal_owners);
            let credited = if ask.first_touch {
                first.get(&actor)
            } else {
                by_id.get(&e.session)
            }
            .filter(|s| matches(s, ask.filters))?
            .clone();
            Some(Goal {
                actor,
                value: money_of(d),
                credited,
            })
        })
        .collect();
    Ok(Read {
        sessions,
        goals,
        truncated: capped || reached.len() as i64 >= MAX_ROWS,
    })
}

struct Totals {
    visitors: f64,
    sessions: f64,
    bounce: Option<f64>,
    time: Option<i64>,
    goals: f64,
    value: f64,
}

fn totals(r: &Read) -> Totals {
    let people: HashSet<&str> = r.sessions.iter().map(|(_, a)| a.as_str()).collect();
    let n = r.sessions.len();
    let bounced = r
        .sessions
        .iter()
        .filter(|(s, _)| s.screen_views <= 1)
        .count();
    Totals {
        visitors: people.len() as f64,
        sessions: n as f64,
        bounce: rate(bounced as f64, n as f64),
        time: average_of(r.sessions.iter().map(|(s, _)| s.time()).sum(), n as i64),
        goals: r.goals.len() as f64,
        value: r.goals.iter().map(|g| g.value).sum(),
    }
}

fn tiles(now: &Totals, before: &Totals) -> Vec<Tile> {
    let t = |key: &str, label: &str, a: f64, b: f64, format: &'static str, hint: &str| {
        tile(key, label, a, b, format, hint)
    };
    let mut bounce = t(
        "traffic-bounce-rate",
        "Bounce rate",
        0.0,
        0.0,
        "percent",
        "Visits that saw one page",
    );
    (bounce.value, bounce.previous, bounce.higher_is_better) = (now.bounce, before.bounce, false);
    let mut time = t(
        "traffic-avg-time",
        "Average visit",
        0.0,
        0.0,
        "duration",
        "Time in front, per visit",
    );
    time.value = now.time.map(|v| v as f64);
    time.previous = before.time.map(|v| v as f64);
    vec![
        t(
            "traffic-visitors",
            "Visitors",
            now.visitors,
            before.visitors,
            "number",
            "Different people and devices",
        ),
        t(
            "traffic-sessions",
            "Visits",
            now.sessions,
            before.sessions,
            "number",
            "Sessions that began in the period",
        ),
        bounce,
        time,
        t(
            "traffic-goals",
            "Goals reached",
            now.goals,
            before.goals,
            "number",
            "Goal events, chosen in Tracking setup",
        ),
        t(
            "traffic-value",
            "Goal value",
            now.value,
            before.value,
            "currency",
            "The value sent with goal events",
        ),
    ]
}

/// What a report is asked for, besides its period.
pub struct Ask<'a> {
    pub narrow: &'a Narrow,
    pub filters: &'a Filters,
    pub goal_events: &'a [String],
    /// Goals go to the person's first session ever instead of the one they happened in.
    pub first_touch: bool,
}

/// The visitors report: tiles against the compared period, visitors and visits over time, and every grouping.
pub async fn report(
    db: &Database,
    org: &str,
    w: &Window,
    ask: &Ask<'_>,
) -> Result<Value, mongodb::error::Error> {
    let now = read(db, org, (w.from, w.to), ask).await?;
    let before = read(db, org, (w.prev_from, w.prev_to), ask).await?;
    let mut visits: HashMap<String, i64> = HashMap::new();
    let mut people: HashMap<String, HashSet<&str>> = HashMap::new();
    for (s, actor) in &now.sessions {
        let b = bucket_of_day(&day_key(s.started, w.offset), w.granularity);
        *visits.entry(b.clone()).or_default() += 1;
        people.entry(b).or_default().insert(actor);
    }
    let groupings: Map<String, Value> = DIMENSIONS
        .iter()
        .map(|(d, _)| {
            (
                (*d).to_owned(),
                json!(groups(d, &now.sessions, &now.goals, ask.first_touch)),
            )
        })
        .collect();
    Ok(json!({
        "tiles": tiles(&totals(&now), &totals(&before)),
        "series": {
            "buckets": w.buckets,
            "counts": w.buckets.iter().map(|b| visits.get(b).copied().unwrap_or(0)).collect::<Vec<_>>(),
            "people": w.buckets.iter().map(|b| people.get(b).map_or(0, HashSet::len)).collect::<Vec<_>>(),
        },
        "groups": groupings,
        "goalEvents": ask.goal_events,
        "truncated": now.truncated || before.truncated,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visit::Visit;

    fn sess(id: &str, channel: &str, views: i64) -> Sess {
        Sess {
            id: id.into(),
            device: format!("d-{id}"),
            screen_views: views,
            foreground: Some(60_000),
            visit: Visit {
                channel: channel.into(),
                ..Visit::default()
            },
            ..Sess::default()
        }
    }

    #[test]
    fn groups_visits_and_credits_goals() {
        // Asha came three times by search and once directly; Ravi once by search.
        let sessions: Vec<(Sess, String)> = [
            ("1", "search", 3, "asha"),
            ("2", "search", 1, "asha"),
            ("3", "search", 1, "asha"),
            ("4", "", 5, "asha"),
            ("5", "search", 2, "ravi"),
        ]
        .map(|(id, c, v, who)| (sess(id, c, v), who.to_owned()))
        .to_vec();
        let goals = vec![Goal {
            actor: "ravi".into(),
            value: 250.0,
            credited: sess("5", "search", 2),
        }];
        let g = groups("channel", &sessions, &goals, false);
        assert_eq!(
            g[0],
            Group {
                key: "search".into(),
                visitors: 2,
                sessions: 4,
                share: 80.0,
                bounce_rate: Some(50.0),
                avg_time_ms: Some(60_000),
                goals: 1,
                goal_rate: Some(50.0),
                value: 250.0,
            }
        );
        assert_eq!((g[1].key.as_str(), g[1].visitors), ("", 1));
        assert_eq!(
            groups("channel", &sessions, &goals, true)[0].goal_rate,
            None
        );
    }

    #[test]
    fn checks_and_applies_filters() {
        let f = |k: &str, v: &str| Filters::from([(k.to_owned(), v.to_owned())]);
        assert!(check_filters(&f("country", "IN")).is_ok());
        assert!(check_filters(&f("$where", "1")).is_err());
        assert!(check_filters(&f("country", "")).is_err());
        assert!(matches(&sess("1", "", 1), &f("channel", NOT_KNOWN)));
        assert!(!matches(&sess("1", "search", 1), &f("channel", NOT_KNOWN)));
        assert!(matches(&sess("1", "search", 1), &f("channel", "search")));
        for (d, _) in DIMENSIONS {
            assert_eq!(value_of(&Sess::default(), d), "");
        }
    }

    #[test]
    fn reads_the_money_of_a_goal() {
        assert_eq!(
            money_of(&doc! { "properties": { "amount": 5, "value": 12.5 } }),
            12.5
        );
        assert_eq!(money_of(&doc! { "properties": { "total": 7_i64 } }), 7.0);
        assert_eq!(money_of(&doc! { "properties": { "value": "9" } }), 0.0);
        assert_eq!(money_of(&doc! {}), 0.0);
    }
}
