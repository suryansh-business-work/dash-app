//! Who won: the order of a contest's people or options, and what was published of it. A published result is never
//! changed. A correction is a new version with its reason; the older ones stay for the team.

use super::play::{ENTRIES, Entry, figures, mail};
use super::points::{self, Earned};
use super::{Contest, Reward, counted, longer, reward_of};
use crate::asks::{self, Ask};
use crate::common::{business, conflict, fields, refuse};
use crate::store::{self, Kept, Row};
use crate::util::{instant, now_ms};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const PUBLISHED: &str = "_contest_results";
/// The approval request that publishes winners.
pub const RESULT: &str = "contest-result";
/// People the team sees in one list.
const SHOWN: i64 = 1000;

/// Somebody, or an option of a vote, with the place they reached.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Place {
    pub rank: i64,
    /// The entry, option or person.
    pub who: String,
    pub name: String,
    pub shown: String,
    pub email: String,
    pub score: f64,
    pub reward: String,
    /// The reward was handed over, and by whom.
    pub given: bool,
    pub given_by: String,
}

impl Place {
    /// What anyone may see.
    pub fn public(&self) -> Value {
        json!({ "rank": self.rank, "shown": self.shown, "score": self.score, "reward": self.reward })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Published {
    /// `contest:<id>` or `board:<board>:<month or year>`.
    pub about: String,
    pub title: String,
    pub version: i64,
    /// Why it was corrected.
    pub reason: String,
    /// What the draw was made with: the same seed gives the same order again.
    pub seed: String,
    pub rows: Vec<Place>,
}

impl Kept for Published {
    const COLL: &'static str = PUBLISHED;
    const GONE: &'static str = "This result no longer exists.";
}

impl Published {
    pub fn public(&self, at: i64) -> Value {
        let rows: Vec<Value> = self.rows.iter().map(Place::public).collect();
        json!({ "title": self.title, "version": self.version, "at": instant(at), "rows": rows })
    }
}

pub fn about(contest: &str) -> String {
    format!("contest:{contest}")
}

/// The version that counts.
pub async fn latest(
    records: &Records,
    org: &str,
    about: &str,
) -> ApiResult<Option<Row<Published>>> {
    let order = doc! { "data.version": -1 };
    let found = store::some(records, org, doc! { "data.about": about }, order, 0, 1).await?;
    Ok(found.into_iter().next())
}

// ---- Who is where ----

/// What decides a place, the most important first, and whether more is better.
fn keys(c: &Contest) -> &'static [(&'static str, i32)] {
    match c.tie.as_str() {
        "share" => &[("data.score", -1), ("_id", 1)],
        "quick" => &[
            ("data.score", -1),
            ("data.took", 1),
            ("data.last", 1),
            ("_id", 1),
        ],
        _ => &[("data.score", -1), ("data.last", 1), ("_id", 1)],
    }
}

/// People who answered something and are in.
fn ranked(contest: &str) -> Document {
    let mut f = counted(contest);
    f.insert("data.last", doc! { "$gt": 0_i64 });
    f
}

#[allow(clippy::cast_precision_loss)]
fn place(e: &Row<Entry>, rank: i64) -> Place {
    let d = &e.data;
    Place {
        rank,
        who: e.id.clone(),
        name: d.name.clone(),
        shown: d.shown.clone(),
        email: d.email.clone(),
        score: d.score as f64,
        ..Place::default()
    }
}

/// Gives equal scores next to each other the same place and leaves the next one out: 1, 1, 3.
fn share(rows: &mut [Place]) {
    for n in 1..rows.len() {
        if rows[n].score.total_cmp(&rows[n - 1].score).is_eq() {
            rows[n].rank = rows[n - 1].rank;
        }
    }
}

/// The best people of a contest, the first first. Equal scores never depend on chance: who was done earlier (or needed
/// less time) is in front, or they share their place.
pub async fn best(records: &Records, row: &Row<Contest>, limit: i64) -> ApiResult<Vec<Place>> {
    let order = keys(&row.data)
        .iter()
        .map(|(k, way)| ((*k).to_owned(), (*way).into()));
    let rows = store::some::<Entry>(
        records,
        &row.org,
        ranked(&row.id),
        order.collect(),
        0,
        limit,
    )
    .await?;
    let mut out: Vec<Place> = (1..).zip(&rows).map(|(n, e)| place(e, n)).collect();
    if row.data.tie == "share" {
        share(&mut out);
    }
    Ok(out)
}

/// The place of one person among all, by the same order.
pub async fn place_of(records: &Records, row: &Row<Contest>, e: &Row<Entry>) -> ApiResult<Value> {
    let d = &e.data;
    let mut ahead = Vec::new();
    let mut same = Document::new();
    let all = keys(&row.data);
    let deciding = if row.data.tie == "share" {
        &all[..1]
    } else {
        all
    };
    for (key, way) in deciding {
        let than = if *way < 0 { "$gt" } else { "$lt" };
        let mut f = same.clone();
        let mine = match *key {
            "data.score" => d.score.into(),
            "data.took" => d.took.into(),
            "data.last" => d.last.into(),
            _ => mongodb::bson::Bson::String(e.id.clone()),
        };
        f.insert(*key, doc! { than: mine.clone() });
        ahead.push(f);
        same.insert(*key, mine);
    }
    let mut f = ranked(&row.id);
    let all = store::count::<Entry>(records, &row.org, f.clone()).await?;
    f.insert("$or", ahead);
    let rank = store::count::<Entry>(records, &row.org, f).await? + 1;
    Ok(json!({ "rank": rank, "of": all }))
}

/// The options of a vote or rating, the best first; equal ones share their place in the order they were written.
async fn options(records: &Records, row: &Row<Contest>) -> ApiResult<Vec<Place>> {
    let counts = figures(records, row).await?;
    let key = if row.data.kind == "rating" {
        "stars"
    } else {
        "count"
    };
    let mut out: Vec<Place> = Vec::new();
    for o in counts
        .iter()
        .filter_map(|q| q["options"].as_array())
        .flatten()
    {
        let text = crate::common::s(&o["text"]);
        let (who, score) = (crate::common::s(&o["id"]), o[key].as_f64().unwrap_or(0.0));
        if score > 0.0 {
            out.push(Place {
                who,
                name: text.clone(),
                shown: text,
                score,
                ..Place::default()
            });
        }
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    for (n, p) in (1..).zip(&mut out) {
        p.rank = n;
    }
    share(&mut out);
    Ok(out)
}

/// The people a draw is made from.
async fn pool(records: &Records, row: &Row<Contest>) -> ApiResult<Vec<Row<Entry>>> {
    let c = &row.data;
    let mut f = counted(&row.id);
    f.insert("data.done", true);
    let mut all = store::find::<Entry>(records, &row.org, f).await?;
    if c.kind == "quiz" {
        all.retain(|e| e.data.score * 100 >= c.draw_from * c.most_points());
    }
    Ok(all)
}

/// The winners as they stand, each with the reward of their place.
async fn winners(records: &Records, row: &Row<Contest>, seed: &str) -> ApiResult<Vec<Place>> {
    let c = &row.data;
    let mut rows = match c.winner.as_str() {
        // A shared last place can have more people than places.
        "score" => {
            best(
                records,
                row,
                if c.tie == "share" { SHOWN } else { c.winners },
            )
            .await?
        }
        "options" => options(records, row).await?,
        _ => {
            let mut all = pool(records, row).await?;
            all.sort_by_cached_key(|e| {
                hex::encode(Sha256::digest(format!("{seed}:{}", e.id).as_bytes()))
            });
            (1..).zip(&all).map(|(n, e)| place(e, n)).collect()
        }
    };
    rows.retain(|p| p.rank <= c.winners);
    reward(&mut rows, &c.rewards);
    Ok(rows)
}

pub fn reward(rows: &mut [Place], rewards: &[Reward]) {
    for p in rows {
        p.reward = reward_of(rewards, p.rank);
    }
}

// ---- Publishing ----

/// What would be published now.
struct Ready {
    title: String,
    rows: Vec<Place>,
    contest: Option<Row<Contest>>,
}

async fn ready(records: &Records, org: &str, about: &str, seed: &str) -> ApiResult<Ready> {
    let found = match about.split_once(':') {
        Some(("contest", id)) => {
            let row = super::get(records, org, id).await?;
            if row.data.state(now_ms()) != "ended" {
                return Err(conflict(
                    "End the contest before its winners are published.",
                ));
            }
            if row.data.winner == "none" {
                return Err(refuse(
                    "Nobody wins in this contest: its page shows the counts.",
                ));
            }
            let rows = winners(records, &row, seed).await?;
            Ready {
                title: row.data.name.clone(),
                rows,
                contest: Some(row),
            }
        }
        Some(("board", rest)) => {
            let (title, rows) = super::board::closing(records, org, rest).await?;
            Ready {
                title,
                rows,
                contest: None,
            }
        }
        _ => return Err(refuse("Say which contest or board it is about.")),
    };
    if found.rows.is_empty() {
        return Err(conflict("There is nobody to rank yet."));
    }
    Ok(found)
}

fn reasoned(version: i64, reason: &str) -> ApiResult<()> {
    if longer(reason, 500) || (version > 1 && reason.chars().count() < 3) {
        return Err(fields(&[(
            "reason",
            "Say what was wrong, in 3 to 500 characters",
        )]));
    }
    Ok(())
}

/// Publishes the winners for everybody; again with a reason to correct them. Two at once give one version, not two.
pub async fn publish(
    records: &Records,
    org: &str,
    about: &str,
    reason: &str,
    by: &str,
) -> ApiResult<Value> {
    let reason = reason.trim();
    let before = latest(records, org, about).await?.map(|p| p.data);
    let version = before.as_ref().map_or(0, |b| b.version) + 1;
    reasoned(version, reason)?;
    let fresh = || uuid::Uuid::new_v4().simple().to_string();
    // A correction draws with the same seed: taking a winner out moves the others up and draws nobody anew.
    let seed = before.as_ref().map_or_else(fresh, |b| b.seed.clone());
    let Ready {
        title,
        mut rows,
        contest,
    } = ready(records, org, about, &seed).await?;
    let old = before.map(|b| b.rows).unwrap_or_default();
    for p in &mut rows {
        if let Some(o) = old.iter().find(|o| o.who == p.who && o.reward == p.reward) {
            p.given = o.given;
            p.given_by.clone_from(&o.given_by);
        }
    }
    let data = Published {
        about: about.into(),
        title,
        version,
        reason: reason.into(),
        seed,
        rows,
    };
    let Some(row) = store::once(records, org, &format!("{about}:v{version}"), data, by).await?
    else {
        return Err(conflict(
            "Somebody else published it at the same moment. Reload the page.",
        ));
    };
    asks::close(records, org, ("work", about), "approved", "Published", by).await?;
    if let Some(contest) = contest.filter(|c| c.data.for_people()) {
        settle_points(records, &contest, &row.data, &old).await?;
        if contest.data.tell_winners {
            tell_winners(records, org, &row.data, &old).await?;
        }
    }
    let won =
        |p: &Place| json!({ "rank": p.rank, "name": p.name, "email": p.email, "reward": p.reward });
    let values = json!({
        "about": about, "name": row.data.title, "version": version, "reason": reason,
        "winners": row.data.rows.iter().map(won).collect::<Vec<_>>(),
    });
    let data = json!({ "id": row.id, "title": row.data.title, "values": values, "changed": [], "source": null });
    crate::common::tell(records, org, "marketing.contest-results.created", by, data).await?;
    Ok(row.json())
}

/// Points for winning: those of the version before are taken back first, so a correction moves them.
async fn settle_points(
    records: &Records,
    contest: &Row<Contest>,
    now: &Published,
    old: &[Place],
) -> ApiResult<()> {
    let record = |version: i64, who: &str| format!("{}:v{version}:{who}", contest.id);
    for p in old {
        let was = record(now.version - 1, &p.who);
        points::undo(
            records,
            &contest.org,
            "contest-win",
            &was,
            "The result was corrected",
        )
        .await?;
    }
    for p in &now.rows {
        let earned = Earned {
            source: "contest-win",
            record: record(now.version, &p.who),
            person: p.email.clone(),
            name: p.name.clone(),
            shown: p.shown.clone(),
            label: format!("{}, place {}", now.title, p.rank),
            amount: 0.0,
            at: now_ms(),
        };
        points::earn(records, &contest.org, &earned).await?;
    }
    Ok(())
}

/// An email to each winner, after a correction only to those for whom something changed.
async fn tell_winners(
    records: &Records,
    org: &str,
    now: &Published,
    old: &[Place],
) -> ApiResult<()> {
    let from = business(records, org).await?;
    let new = |p: &&Place| {
        !old.iter()
            .any(|o| o.who == p.who && o.rank == p.rank && o.reward == p.reward)
    };
    for p in now.rows.iter().filter(new) {
        let gets = if p.reward.is_empty() {
            String::new()
        } else {
            format!(" You get: {}.", p.reward)
        };
        let (name, rank, title) = (&p.name, p.rank, &now.title);
        let body =
            format!("Hello {name},\n\nyou reached place {rank} in “{title}” of {from}.{gets}");
        mail(
            records,
            org,
            "winner",
            &p.email,
            &format!("You won: {title}"),
            &body,
        )
        .await?;
    }
    Ok(())
}

/// Asks an owner or admin to publish the winners, or to correct them.
pub async fn ask(
    records: &Records,
    org: &str,
    about: &str,
    reviewer: &str,
    reason: &str,
    by: &str,
) -> ApiResult<Value> {
    let version = latest(records, org, about)
        .await?
        .map_or(1, |p| p.data.version + 1);
    reasoned(version, reason.trim())?;
    let found = ready(records, org, about, "").await?;
    let same = [("status", "pending"), ("kind", RESULT), ("work", about)];
    let same = Map::from_iter(same.map(|(k, v)| (k.to_owned(), json!(v))));
    if !records.all(org, "approvals", &same).await?.is_empty() {
        return Err(conflict(
            "Somebody asked for it already. An owner or admin decides.",
        ));
    }
    let request = Ask {
        kind: RESULT,
        title: format!("Publish the winners: {}", found.title),
        reviewer,
        details: reason.into(),
        about: vec![("work", about.to_owned())],
    };
    Ok(asks::open(records, org, request, by).await?.json())
}

/// What a decided request does: approved publishes, anything else leaves it as it is.
pub async fn decided(
    records: &Records,
    org: &str,
    about: &str,
    decision: &str,
    reason: &str,
    by: &str,
) -> ApiResult<Value> {
    if decision != "approved" {
        return Ok(Value::Null);
    }
    publish(records, org, about, reason, by).await
}

/// Notes that a winner got their reward, or that it was a mistake.
pub async fn hand_over(
    records: &Records,
    org: &str,
    about: &str,
    who: &str,
    given: bool,
    by: &str,
) -> ApiResult<Value> {
    let row = latest(records, org, about).await?;
    let Some(row) = row.filter(|r| r.data.rows.iter().any(|p| p.who == who)) else {
        return Err(ApiError::not_found(
            "This winner is not in the published result.",
        ));
    };
    let with = |p: &mut Published| {
        for w in p.rows.iter_mut().filter(|w| w.who == who) {
            w.given = given;
            w.given_by = if given { by.to_owned() } else { String::new() };
        }
    };
    Ok(store::change(records, org, &row.id, with).await?.json())
}

/// Every version about something, the newest first.
pub async fn versions(records: &Records, org: &str, about: &str) -> ApiResult<Vec<Value>> {
    let (mine, order) = (doc! { "data.about": about }, doc! { "data.version": -1 });
    let rows = store::some::<Published>(records, org, mine, order, 0, 100).await?;
    Ok(rows.iter().map(Row::json).collect())
}

// ---- For the team ----

/// One contest: its people, counts, how it stands and what was published.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let row = super::get(records, org, id).await?;
    let c = &row.data;
    let mut done = counted(id);
    done.insert("data.done", true);
    let standing = match c.winner.as_str() {
        "score" => best(records, &row, 50).await?,
        "options" => options(records, &row).await?,
        _ => Vec::new(),
    };
    let in_draw = if c.winner == "draw" {
        Some(pool(records, &row).await?.len())
    } else {
        None
    };
    let waiting = doc! { "data.contest": id, "data.confirmed": false };
    let out = doc! { "data.contest": id, "data.out": { "$ne": "" } };
    Ok(json!({
        "contest": super::shown(records, &row).await?,
        "people": {
            "in": store::count::<Entry>(records, org, counted(id)).await?,
            "done": store::count::<Entry>(records, org, done).await?,
            "unconfirmed": store::count::<Entry>(records, org, waiting).await?,
            "out": store::count::<Entry>(records, org, out).await?,
            "inDraw": in_draw,
        },
        "figures": figures(records, &row).await?, "standing": standing,
        "versions": versions(records, org, &about(id)).await?,
    }))
}

fn entry_json(c: &Contest, e: &Row<Entry>) -> Value {
    let d = &e.data;
    let said = c.questions.iter().filter_map(|q| {
        let a = d.answers.get(&q.id)?;
        let parts = q.options.iter().filter_map(|o| {
            let stars = a.stars.get(&o.id).map(|n| format!("{}: {n}", o.text));
            stars.or_else(|| (o.id == a.pick).then(|| o.text.clone()))
        });
        let said = parts.collect::<Vec<_>>().join(", ");
        Some(json!({ "question": q.text, "said": said, "right": a.right }))
    });
    let when = |ms: i64| (ms > 0).then(|| instant(ms));
    json!({
        "id": e.id, "email": d.email, "name": d.name, "shown": d.shown, "consent": d.consent, "news": !d.news.is_empty(),
        "score": d.score, "done": d.done, "startedAt": when(d.started), "answeredAt": when(d.last),
        "seconds": d.took / 1000, "out": d.out, "answers": said.collect::<Vec<_>>(),
    })
}

/// Who takes part, the best first; addresses that were never confirmed are left out.
pub async fn entries(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let row = super::get(records, org, id).await?;
    let known = doc! { "data.contest": id, "data.confirmed": true };
    let total = store::count::<Entry>(records, org, known.clone()).await?;
    let order = doc! { "data.score": -1, "data.last": 1, "_id": 1 };
    let rows = store::some::<Entry>(records, org, known, order, 0, SHOWN).await?;
    let items: Vec<Value> = rows.iter().map(|e| entry_json(&row.data, e)).collect();
    Ok(json!({ "items": items, "total": total }))
}

/// Takes somebody out of a contest with the reason, or back in with an empty one. Their answers stay on file.
pub async fn take_out(
    records: &Records,
    org: &str,
    contest: &str,
    entry: &str,
    why: &str,
) -> ApiResult<Value> {
    let why = why.trim().to_owned();
    if longer(&why, 300) {
        return Err(fields(&[("why", "Keep it under 300 characters")]));
    }
    let row = super::get(records, org, contest).await?;
    let known = store::get::<Entry>(records, org, entry).await?;
    if known.data.contest != contest {
        return Err(refuse("This entry belongs to another contest."));
    }
    let e = store::change::<Entry>(records, org, entry, |e| e.out.clone_from(&why)).await?;
    if !why.is_empty() {
        points::undo(
            records,
            org,
            "contest-entry",
            entry,
            "Taken out of the contest",
        )
        .await?;
    }
    Ok(entry_json(&row.data, &e))
}

/// The collections of contests and points, with their indexes.
pub fn indexes() -> Vec<(&'static str, Vec<Document>)> {
    vec![
        (
            ENTRIES,
            vec![
                doc! { "orgId": 1, "data.contest": 1, "data.score": -1, "data.last": 1 },
                doc! { "orgId": 1, "data.contest": 1, "data.tokens": 1 },
            ],
        ),
        (
            PUBLISHED,
            vec![doc! { "orgId": 1, "data.about": 1, "data.version": -1 }],
        ),
        (super::CONTESTS, vec![doc! { "orgId": 1, "at": -1 }]),
        (super::TEMPLATES, vec![doc! { "orgId": 1, "at": -1 }]),
        (
            points::LEDGER,
            vec![
                doc! { "orgId": 1, "at": -1 },
                doc! { "orgId": 1, "board": 1, "counts": 1 },
                doc! { "orgId": 1, "source": 1, "record": 1 },
                doc! { "orgId": 1, "person": 1, "at": -1 },
            ],
        ),
        (points::HOLDERS, vec![doc! { "orgId": 1, "person": 1 }]),
    ]
}
