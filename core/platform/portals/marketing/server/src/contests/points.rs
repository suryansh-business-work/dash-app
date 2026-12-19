//! Points for what people do. Each organization says which action counts how much on which board; the history
//! (`_points_ledger`) is only ever added to, with one line for each thing that happened, so the same event told twice
//! counts once. A cancelled order writes a second line that takes its points back. What somebody has is kept beside it
//! (`_points_holders`) in the same transaction and never goes below what the organization allows.

use super::longer;
use crate::common::{fields, keep_settings, refuse, settings};
use crate::util::{
    DAY_MS, day_key, day_start, email_key, instant, now_ms, num, parse_instant, text,
};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use mongodb::error::TRANSIENT_TRANSACTION_ERROR;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

pub const LEDGER: &str = "_points_ledger";
pub const HOLDERS: &str = "_points_holders";
const KIND: &str = "points";
const MANUAL: &str = "manual";
/// The most one line may count.
const MOST: i64 = 1_000_000;

/// What can earn points, and the records of other portals it is read from (none: something of Marketing's own).
pub const SOURCES: [(&str, &str); 7] = [
    ("orders", "ecomm.orders."),
    ("reviews", "ecomm.reviews."),
    ("bookings", "bookings.bookings."),
    ("payments", "finance.payments."),
    ("leads", "crm.leads."),
    ("contest-entry", ""),
    ("contest-win", ""),
];

pub fn bindings() -> Vec<String> {
    ["ecomm.reviews.*", "bookings.bookings.*"]
        .map(String::from)
        .into()
}

// ---- What the organization decides ----

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Board {
    /// Small letters, digits and hyphens; it is in the address of the public page and stays.
    pub id: String,
    pub name: String,
    pub about: String,
    /// Anyone with the link sees the best places, with the names people picked or their initials.
    pub public: bool,
    /// How many places the public page shows, 3 to 100.
    pub top: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Rule {
    /// What people read in their history, in the organization's own words: "Purchase".
    pub name: String,
    /// orders, reviews, bookings, payments, leads, contest-entry or contest-win.
    pub source: String,
    /// The id of a board.
    pub board: String,
    /// 0 to 100,000.
    pub points: i64,
    /// Give the points for every full amount of this much money (orders, payments, bookings); 0 gives them once.
    pub per: f64,
    /// The most points one of them counts; 0 for no limit.
    pub most: i64,
    /// How many of them count for one person in a day; 0 for no limit.
    pub per_day: i64,
    pub on: bool,
}

/// What finishing a month or year on some places of a board brings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Prize {
    pub board: String,
    /// month or year.
    pub period: String,
    pub from: i64,
    pub to: i64,
    pub title: String,
    pub about: String,
    pub on: bool,
}

impl Prize {
    pub fn reward(&self) -> super::Reward {
        super::Reward {
            from: self.from,
            to: self.to,
            title: self.title.clone(),
            about: self.about.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Plan {
    pub boards: Vec<Board>,
    pub rules: Vec<Rule>,
    pub rewards: Vec<Prize>,
    /// The least points somebody can have: 0, or below it down to -100,000.
    pub lowest: i64,
}

impl Default for Plan {
    /// One board and the usual actions, all switched off: nothing counts until somebody decides it.
    fn default() -> Self {
        let rule = |name: &str, source: &str, points| Rule {
            name: name.into(),
            source: source.into(),
            board: "customers".into(),
            points,
            ..Rule::default()
        };
        Self {
            boards: vec![Board {
                id: "customers".into(),
                name: "Customers".into(),
                top: 20,
                ..Board::default()
            }],
            rules: vec![
                rule("Purchase", "orders", 10),
                rule("Review", "reviews", 5),
                rule("Visit", "bookings", 10),
                rule("Took part in a contest", "contest-entry", 2),
                rule("Won a contest", "contest-win", 50),
            ],
            rewards: Vec::new(),
            lowest: 0,
        }
    }
}

impl Plan {
    pub fn board(&self, id: &str) -> Option<&Board> {
        self.boards.iter().find(|b| b.id == id)
    }

    fn tidy(mut self) -> Self {
        for b in &mut self.boards {
            b.id = b.id.trim().to_lowercase();
            b.name = b.name.trim().into();
        }
        for r in &mut self.rules {
            r.name = r.name.trim().into();
        }
        for r in &mut self.rewards {
            r.title = r.title.trim().into();
        }
        self
    }

    fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        let slug = |s: &str| {
            let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
            (1..=40).contains(&s.len()) && s.bytes().all(plain)
        };
        let ids: HashSet<&str> = self.boards.iter().map(|b| b.id.as_str()).collect();
        let named = |b: &Board| {
            slug(&b.id)
                && !b.name.is_empty()
                && !longer(&b.name, 60)
                && !longer(&b.about, 500)
                && (3..=100).contains(&b.top)
        };
        if !(1..=10).contains(&self.boards.len())
            || ids.len() != self.boards.len()
            || !self.boards.iter().all(named)
        {
            out.push((
                "boards",
                "Use 1 to 10 boards, each with its own short id, a name and 3 to 100 places",
            ));
        }
        let known = |id: &str| ids.contains(id);
        let money = ["orders", "payments", "bookings"];
        let good = |r: &Rule| {
            !r.name.is_empty()
                && !longer(&r.name, 60)
                && SOURCES.iter().any(|(s, _)| *s == r.source)
                && known(&r.board)
                && (0..=100_000).contains(&r.points)
                && (r.per == 0.0
                    || ((0.01..=1e9).contains(&r.per) && money.contains(&r.source.as_str())))
                && (0..=MOST).contains(&r.most)
                && (0..=1000).contains(&r.per_day)
        };
        if self.rules.len() > 40 || !self.rules.iter().all(good) {
            out.push(("rules", "Give each action a name, a board and 0 to 100,000 points; only money counts by amount"));
        }
        let once: HashSet<(&str, &str)> = self
            .rules
            .iter()
            .map(|r| (r.board.as_str(), r.source.as_str()))
            .collect();
        if once.len() != self.rules.len() {
            out.push((
                "rules",
                "Each action counts once on a board: change the rule that is there",
            ));
        }
        let fair = |p: &Prize| {
            known(&p.board)
                && ["month", "year"].contains(&p.period.as_str())
                && p.reward().problem(100).is_none()
        };
        if self.rewards.len() > 50 || !self.rewards.iter().all(fair) {
            out.push((
                "rewards",
                "Give each reward a board, a month or year, places from 1 to 100 and a name",
            ));
        }
        if !(-100_000..=0).contains(&self.lowest) {
            out.push(("lowest", "Give 0 or a number down to -100,000"));
        }
        out
    }
}

pub async fn plan(records: &Records, org: &str) -> ApiResult<Plan> {
    settings(records, org, KIND).await
}

/// Keeps the rules. What was given before stays as it is; a board with a history cannot go.
pub async fn keep_plan(records: &Records, org: &str, p: Plan, by: &str) -> ApiResult<Plan> {
    let p = p.tidy();
    let problems = p.problems();
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    for b in &plan(records, org).await?.boards {
        let used = doc! { "orgId": org, "board": &b.id };
        let coll = records.db.collection::<Document>(LEDGER);
        if p.board(&b.id).is_none() && coll.count_documents(used).await? > 0 {
            return Err(fields(&[(
                "boards",
                format!("“{}” has a history and has to stay", b.name),
            )]));
        }
    }
    keep_settings(records, org, KIND, &p, by).await?;
    Ok(p)
}

// ---- The history ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    #[serde(rename = "_id")]
    pub id: String,
    #[serde(rename = "orgId")]
    pub org: String,
    pub board: String,
    /// The email address, or the phone number of who has none.
    pub person: String,
    pub name: String,
    pub source: String,
    pub record: String,
    /// The rule's name, and what happened: "#1042".
    pub rule: String,
    pub label: String,
    pub points: i64,
    /// When it was written, and the moment it counts for on the boards.
    pub at: i64,
    pub counts: i64,
    pub by: String,
    pub note: String,
    /// The line it takes back; empty for all others.
    pub undoes: String,
}

impl Line {
    pub fn json(&self) -> Value {
        json!({
            "id": self.id, "board": self.board, "person": self.person, "name": self.name, "source": self.source,
            "rule": self.rule, "label": self.label, "points": self.points, "at": instant(self.at),
            "counts": instant(self.counts), "by": self.by, "note": self.note, "undo": !self.undoes.is_empty(),
        })
    }
}

/// What came of adding a line.
#[derive(Debug, PartialEq, Eq)]
enum Added {
    /// It is in the history; what the person has now.
    Done(i64),
    /// It was there already, or the person reached the day's limit.
    Not,
    /// It would take more than the person has.
    TooLow(i64),
}

/// How a line may be changed on its way into the history.
#[derive(Clone, Copy)]
struct Bounds {
    lowest: i64,
    /// Lines of this source that count for one person in a day, and when that day starts; 0 for all.
    per_day: i64,
    day: i64,
    /// Take what is there when it is less than asked for, instead of refusing.
    partly: bool,
}

/// Adds a line and what it counts in one transaction. The holder is touched first, so two lines for one person at the
/// same moment wait for each other.
async fn add(records: &Records, line: &Line, shown: &str, bounds: Bounds) -> ApiResult<Added> {
    let twice = |e: &mongodb::error::Error| e.to_string().contains("E11000");
    let mut wait = 5;
    loop {
        match try_add(records, line, shown, bounds).await {
            Err(e) if twice(&e) && e.to_string().contains(LEDGER) => return Ok(Added::Not),
            // Somebody else writes for the same person, or made their first line a moment ago.
            Err(e)
                if wait < 1500 && (e.contains_label(TRANSIENT_TRANSACTION_ERROR) || twice(&e)) =>
            {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                wait *= 2;
            }
            done => return Ok(done?),
        }
    }
}

async fn try_add(
    records: &Records,
    line: &Line,
    shown: &str,
    b: Bounds,
) -> mongodb::error::Result<Added> {
    let holders = records.db.collection::<Document>(HOLDERS);
    let ledger = records.db.collection::<Line>(LEDGER);
    // Dropping the session on the way out takes everything back that was not committed.
    let mut s = records.client.start_session().await?;
    if records.transactions {
        s.start_transaction().await?;
    }
    let me = doc! { "_id": format!("{}:{}:{}", line.org, line.board, line.person) };
    let mut set = doc! { "orgId": &line.org, "board": &line.board, "person": &line.person, "touched": line.at };
    for (key, value) in [("name", line.name.as_str()), ("shown", shown)] {
        if !value.is_empty() {
            set.insert(key, value);
        }
    }
    let first = doc! { "$set": set, "$setOnInsert": { "balance": 0_i64 } };
    holders
        .update_one(me.clone(), first)
        .upsert(true)
        .session(&mut s)
        .await?;
    let held = holders
        .find_one(me.clone())
        .session(&mut s)
        .await?
        .unwrap_or_default();
    let balance = held.get_i64("balance").unwrap_or(0);
    if b.per_day > 0 {
        let same = doc! {
            "orgId": &line.org, "board": &line.board, "person": &line.person, "source": &line.source, "undoes": "",
            "counts": { "$gte": b.day, "$lt": b.day + DAY_MS },
        };
        let n = ledger.count_documents(same).session(&mut s).await?;
        if i64::try_from(n).unwrap_or(i64::MAX) >= b.per_day {
            return Ok(Added::Not);
        }
    }
    let mut line = line.clone();
    if balance + line.points < b.lowest && line.points < 0 {
        if !b.partly {
            return Ok(Added::TooLow(balance));
        }
        line.points = (b.lowest - balance).min(0);
    }
    ledger.insert_one(&line).session(&mut s).await?;
    let more = doc! { "$inc": { "balance": line.points } };
    holders.update_one(me, more).session(&mut s).await?;
    if records.transactions {
        s.commit_transaction().await?;
    }
    Ok(Added::Done(balance + line.points))
}

/// Tells the other portals that somebody's points changed.
async fn tell(records: &Records, line: &Line, balance: i64) -> ApiResult<()> {
    let values = json!({
        "person": line.person, "name": line.name, "board": line.board, "points": line.points, "balance": balance,
        "source": line.source, "label": line.label,
    });
    let data = json!({ "id": line.id, "title": line.rule, "values": values, "changed": [], "source": null });
    crate::common::tell(
        records,
        &line.org,
        "marketing.points.created",
        &line.by,
        data,
    )
    .await
}

/// Something a person did that may count.
#[derive(Debug, Clone, Default)]
pub struct Earned {
    pub source: &'static str,
    /// Its id: the same one never counts twice on a board.
    pub record: String,
    pub person: String,
    pub name: String,
    /// The name others may see, when the person picked one.
    pub shown: String,
    pub label: String,
    pub amount: f64,
    pub at: i64,
}

/// What a rule gives for an amount.
fn worth(r: &Rule, amount: f64) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    let times = if r.per > 0.0 {
        (amount / r.per + 1e-9).floor().clamp(0.0, 1e9) as i64
    } else {
        1
    };
    let all = r.points.saturating_mul(times).min(MOST);
    if r.most > 0 { all.min(r.most) } else { all }
}

/// Gives the points every rule for this action says.
pub async fn earn(records: &Records, org: &str, e: &Earned) -> ApiResult<()> {
    if e.person.is_empty() {
        return Ok(());
    }
    let plan = plan(records, org).await?;
    let offset = crate::api_planner::clock(records, org).await?;
    let day = day_start(&day_key(e.at, offset), offset).unwrap_or(e.at);
    for r in plan.rules.iter().filter(|r| r.on && r.source == e.source) {
        let points = worth(r, e.amount);
        if points <= 0 {
            continue;
        }
        let line = Line {
            id: format!("{org}:{}:{}:{}", r.board, e.source, e.record),
            org: org.into(),
            board: r.board.clone(),
            person: e.person.clone(),
            name: e.name.clone(),
            source: e.source.into(),
            record: e.record.clone(),
            rule: r.name.clone(),
            label: e.label.clone(),
            points,
            at: now_ms(),
            counts: e.at,
            by: super::play::WHO.into(),
            note: String::new(),
            undoes: String::new(),
        };
        let bounds = Bounds {
            lowest: plan.lowest,
            per_day: r.per_day,
            day,
            partly: false,
        };
        if let Added::Done(balance) = add(records, &line, &e.shown, bounds).await? {
            tell(records, &line, balance).await?;
        }
    }
    Ok(())
}

/// Takes back what something gave, on every board. It counts for the day the points were for, so a cancelled order of
/// last month does not pull somebody down this month.
pub async fn undo(
    records: &Records,
    org: &str,
    source: &str,
    record: &str,
    why: &str,
) -> ApiResult<()> {
    let ledger = records.db.collection::<Line>(LEDGER);
    let found =
        ledger.find(doc! { "orgId": org, "source": source, "record": record, "undoes": "" });
    let lines: Vec<Line> = found.await?.try_collect().await?;
    let lowest = plan(records, org).await?.lowest;
    for was in lines {
        let line = Line {
            id: format!("{}:undo", was.id),
            points: -was.points,
            at: now_ms(),
            by: super::play::WHO.into(),
            note: why.into(),
            undoes: was.id.clone(),
            ..was
        };
        let bounds = Bounds {
            lowest,
            per_day: 0,
            day: 0,
            partly: true,
        };
        if let Added::Done(balance) = add(records, &line, "", bounds).await? {
            tell(records, &line, balance).await?;
        }
    }
    Ok(())
}

/// Points given or taken by hand.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Give {
    pub board: String,
    pub email: String,
    pub name: String,
    /// Below zero takes points away; nobody ends below what the organization allows.
    pub points: i64,
    /// Why, for the history.
    pub note: String,
    /// The caller's own id for this one, so that sending it twice counts once.
    pub once: String,
}

pub async fn give(records: &Records, org: &str, g: Give, by: &str) -> ApiResult<Value> {
    let plan = plan(records, org).await?;
    let (person, note) = (email_key(&g.email), g.note.trim().to_owned());
    let mut problems = Vec::new();
    if plan.board(&g.board).is_none() {
        problems.push(("board", "Pick a board"));
    }
    if !is_email(&person) || person.len() > 200 {
        problems.push(("email", "Give their email address"));
    }
    if longer(&g.name, 120) {
        problems.push(("name", "Keep the name under 120 characters"));
    }
    if g.points == 0 || !(-100_000..=100_000).contains(&g.points) {
        problems.push((
            "points",
            "Give a number from -100,000 to 100,000, but not 0",
        ));
    }
    if !(3..=300).contains(&note.chars().count()) {
        problems.push(("note", "Say why, in 3 to 300 characters"));
    }
    if g.once.len() > 64 {
        problems.push(("once", "Keep the id under 64 characters"));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let once = if g.once.is_empty() {
        uuid::Uuid::new_v4().simple().to_string()
    } else {
        g.once
    };
    let now = now_ms();
    let line = Line {
        id: format!("{org}:{}:{MANUAL}:{once}", g.board),
        org: org.into(),
        board: g.board,
        person,
        name: g.name.trim().into(),
        source: MANUAL.into(),
        record: once,
        rule: "By hand".into(),
        label: String::new(),
        points: g.points,
        at: now,
        counts: now,
        by: by.into(),
        note,
        undoes: String::new(),
    };
    let bounds = Bounds {
        lowest: plan.lowest,
        per_day: 0,
        day: 0,
        partly: false,
    };
    match add(records, &line, "", bounds).await? {
        Added::Done(balance) => {
            tell(records, &line, balance).await?;
            Ok(json!({ "line": line.json(), "balance": balance }))
        }
        Added::Not => Err(crate::common::conflict("This was saved already.")),
        Added::TooLow(has) => {
            let left = has - plan.lowest;
            Err(fields(&[(
                "points",
                format!("They have {has}: you can take {left} at most"),
            )]))
        }
    }
}

/// What the list of the history asks for.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Search {
    pub board: String,
    /// An action like orders, or manual.
    pub source: String,
    /// Part of an address, a name or what happened.
    pub q: String,
    /// From 1.
    pub page: i64,
    /// 1 to 200; 25 when left out.
    pub size: i64,
    /// at or points, with a minus for the highest first; the newest first when left out.
    pub sort: String,
}

/// Text to look for as it is, without the meaning signs have in a pattern.
fn literal(q: &str) -> String {
    let safe = |c: char| {
        if c.is_alphanumeric() || !c.is_ascii() {
            c.to_string()
        } else {
            format!("\\{c}")
        }
    };
    q.chars().map(safe).collect()
}

/// The history, the newest first.
pub async fn history(records: &Records, org: &str, s: &Search) -> ApiResult<Value> {
    let mut f = doc! { "orgId": org };
    for (key, value) in [("board", &s.board), ("source", &s.source)] {
        if !value.is_empty() {
            f.insert(key, value);
        }
    }
    let q = s.q.trim();
    if longer(q, 200) {
        return Err(refuse("Search with fewer characters."));
    }
    if !q.is_empty() {
        let like = doc! { "$regex": literal(q), "$options": "i" };
        let keys = ["person", "name", "label"];
        f.insert("$or", keys.map(|k| doc! { k: like.clone() }).to_vec());
    }
    let order = match s.sort.as_str() {
        "at" => doc! { "at": 1, "_id": 1 },
        "points" => doc! { "points": 1, "_id": 1 },
        "-points" => doc! { "points": -1, "_id": 1 },
        _ => doc! { "at": -1, "_id": 1 },
    };
    let size = if s.size == 0 {
        25
    } else {
        s.size.clamp(1, 200)
    };
    let skip = u64::try_from((s.page.max(1) - 1).saturating_mul(size)).unwrap_or(0);
    let ledger = records.db.collection::<Line>(LEDGER);
    let total = ledger.count_documents(f.clone()).await?;
    let found = ledger.find(f).sort(order).skip(skip).limit(size);
    let lines: Vec<Line> = found.await?.try_collect().await?;
    Ok(json!({ "items": lines.iter().map(Line::json).collect::<Vec<_>>(), "total": total }))
}

/// One person: what they have on each board and their last lines.
pub async fn person(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let person = email_key(email);
    let mine = doc! { "orgId": org, "person": &person };
    let holders = records.db.collection::<Document>(HOLDERS);
    let held: Vec<Document> = holders
        .find(mine.clone())
        .sort(doc! { "board": 1 })
        .await?
        .try_collect()
        .await?;
    let Some(first) = held.first() else {
        return Err(ApiError::not_found("Nobody has points under this address."));
    };
    let name = first.get_str("name").unwrap_or_default();
    let boards = held.iter().map(|d| {
        json!({ "board": d.get_str("board").unwrap_or_default(), "balance": d.get_i64("balance").unwrap_or(0) })
    });
    let ledger = records.db.collection::<Line>(LEDGER);
    let found = ledger
        .find(mine)
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(100);
    let lines: Vec<Line> = found.await?.try_collect().await?;
    Ok(json!({
        "person": person, "name": name, "boards": boards.collect::<Vec<_>>(),
        "lines": lines.iter().map(Line::json).collect::<Vec<_>>(),
    }))
}

// ---- What other portals tell ----

/// What an event of another portal means: whether the thing counts now, and whether this change made it count.
fn read(source: &'static str, ev: &Envelope) -> Option<(Earned, bool)> {
    let v = ev.data["values"].as_object()?;
    let is = |k: &str, what: &str| text(v, k).as_deref() == Some(what);
    let (counts, key, name, total) = match source {
        "orders" => {
            let real = v.get("test") != Some(&json!(true)) && !is("status", "cancelled");
            let paid = is("paymentStatus", "paid") || is("paymentStatus", "partly-refunded");
            (real && paid, "paymentStatus", "customerName", "total")
        }
        "reviews" => (is("status", "published"), "status", "reviewer", ""),
        "bookings" => (is("status", "completed"), "status", "name", "price"),
        "payments" => (is("status", "success"), "status", "customer", "total"),
        _ => (is("stage", "converted"), "stage", "name", "value"),
    };
    let changed = ev.data["changed"]
        .as_array()
        .is_some_and(|c| c.iter().any(|x| x == key));
    let fresh = ev.kind.ends_with(".created") || changed;
    let get = |k: &str| text(v, k).unwrap_or_default();
    let email = email_key(&get(if source == "payments" {
        "customerEmail"
    } else {
        "email"
    }));
    let earned = Earned {
        source,
        record: ev.data["id"].as_str()?.to_owned(),
        person: if email.is_empty() {
            get("phone")
        } else {
            email
        },
        name: get(name),
        shown: String::new(),
        label: ev.data["title"].as_str().unwrap_or_default().to_owned(),
        amount: num(v, total).unwrap_or(0.0),
        at: parse_instant(&ev.occurred_at).unwrap_or_else(now_ms),
    };
    (counts && fresh || !counts).then_some((earned, counts))
}

/// Gives or takes back points for what another portal tells of.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let from = |(_, kind): &&(&str, &str)| !kind.is_empty() && ev.kind.starts_with(kind);
    let Some((source, _)) = SOURCES.iter().find(from) else {
        return Ok(());
    };
    let org = ev.org_id.as_str();
    if ev.kind.ends_with(".deleted") {
        let id = ev.data["id"].as_str().unwrap_or_default();
        return undo(records, org, source, id, "Deleted").await;
    }
    match read(source, ev) {
        Some((e, true)) => earn(records, org, &e).await,
        Some((e, false)) => undo(records, org, source, &e.record, "Cancelled or taken back").await,
        None => Ok(()),
    }
}
