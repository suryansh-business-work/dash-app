//! Contests: quizzes, polls, votes, ratings and prize draws on a public page. What a contest is and when it changes
//! state is here; `play.rs` is what people call from the public page, `results.rs` who won and what was published,
//! `points.rs` the points of people and `board.rs` the leaderboards made of them.

mod api;
mod board;
mod play;
mod points;
mod results;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_points;

pub use api::{router, tools};
pub use play::{ENTRIES, public_router};
pub use points::{bindings, on_event};
pub use results::{PUBLISHED, RESULT, decided as result_decided, indexes};

use crate::asks::{self, Ask};
use crate::common::{Viewer, conflict, fields, refuse};
use crate::store::{self, Kept, Row};
use crate::util::{instant, now_ms, parse_instant};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const CONTESTS: &str = "_contests";
pub const TEMPLATES: &str = "_contest_templates";
/// The approval request that puts a contest on.
pub const START: &str = "contest";
const MAX_CONTESTS: i64 = 500;
const MAX_TEMPLATES: i64 = 100;
const MAX_ENTRIES: i64 = 50_000;

/// One thing somebody can pick, or (in a vote or rating) who or what is judged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Choice {
    /// Given by the server when empty.
    pub id: String,
    pub text: String,
    /// The https address of a picture.
    pub image: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Question {
    /// Given by the server when empty.
    pub id: String,
    pub text: String,
    pub options: Vec<Choice>,
    /// Quiz: the place of the right option in `options`, from 0. Never sent to the public page before an answer.
    pub correct: usize,
    /// Quiz: what a right answer counts, 1 to 1,000.
    pub points: i64,
    /// Quiz: shown with the right answer.
    pub explain: String,
}

/// What people on some places get.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Reward {
    /// The first and the last place that get it; the same for one place.
    pub from: i64,
    pub to: i64,
    pub title: String,
    pub about: String,
}

impl Reward {
    /// What is wrong with it, when places up to `most` can get one.
    pub fn problem(&self, most: i64) -> Option<&'static str> {
        if self.title.trim().is_empty() || longer(&self.title, 120) || longer(&self.about, 500) {
            return Some("Name each reward in up to 120 characters and describe it in up to 500");
        }
        let places = 1 <= self.from && self.from <= self.to && self.to <= most;
        (!places)
            .then_some("A reward goes to places that can win, the first one not after the last")
    }
}

/// The reward of a place, when there is one.
pub fn reward_of(all: &[Reward], rank: i64) -> String {
    let mine = all.iter().find(|r| (r.from..=r.to).contains(&rank));
    mine.map(|r| r.title.clone()).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Contest {
    pub name: String,
    pub about: String,
    /// What people agree to play by: who may enter, how winners are found, how prizes are handed over.
    pub rules: String,
    /// quiz (right answers score), poll (opinions), vote (one option wins), rating (stars for each option) or draw
    /// (people enter, winners are drawn).
    pub kind: String,
    /// draft, waiting (for approval), on, paused, ended, cancelled or archived; changed with actions only.
    pub status: String,
    /// From when and until when, as ISO 8601 instants; without an end it goes on until it is ended.
    pub starts_at: String,
    pub ends_at: String,
    pub questions: Vec<Question>,
    /// Rating: the most stars, 2 to 10.
    pub scale: i64,
    /// score (the most points), draw (by chance), options (the option most people picked or rated best) or none.
    pub winner: String,
    /// How many places win, 1 to 100.
    pub winners: i64,
    /// Equal scores: first (who was done earlier), quick (who needed less time) or share (they share the place).
    pub tie: String,
    /// Draw among a quiz: the least percent of the points to take part in the draw, 0 to 100.
    pub draw_from: i64,
    pub rewards: Vec<Reward>,
    /// When people see the counts and the best places: after (their own answer), end or never.
    pub results: String,
    /// When people see the right answers: each (after each answer), end or never.
    pub reveal: String,
    /// What people agree to, with a tick they set themselves.
    pub consent: String,
    /// A second tick nobody has to set: news by email. Empty does not ask.
    pub news: String,
    /// Confirm every email address with a code, so that nobody takes part twice.
    pub check_email: bool,
    /// Show it on the organization's public list of contests.
    pub listed: bool,
    /// Tell the winners by email when the results are published.
    pub tell_winners: bool,
    /// The most people who can enter; 0 for no limit.
    pub max_entries: i64,
    /// What people read when they are done.
    pub thanks: String,
}

impl Default for Contest {
    fn default() -> Self {
        let text = String::new;
        Self {
            name: text(),
            about: text(),
            rules: text(),
            kind: "quiz".into(),
            status: "draft".into(),
            starts_at: text(),
            ends_at: text(),
            questions: Vec::new(),
            scale: 5,
            winner: "score".into(),
            winners: 3,
            tie: "first".into(),
            draw_from: 0,
            rewards: Vec::new(),
            results: "after".into(),
            reveal: "each".into(),
            consent: text(),
            news: text(),
            check_email: true,
            listed: true,
            tell_winners: true,
            max_entries: 0,
            thanks: text(),
        }
    }
}

impl Kept for Contest {
    const COLL: &'static str = CONTESTS;
    const GONE: &'static str = "This contest no longer exists.";
}

/// A contest to start new ones from: everything but its dates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub contest: Contest,
}

impl Kept for Template {
    const COLL: &'static str = TEMPLATES;
    const GONE: &'static str = "This template no longer exists.";
}

// ---- Rules ----

pub fn longer(s: &str, max: usize) -> bool {
    s.chars().count() > max
}

/// Gives every entry without an id of its own the next free one.
fn number(letter: &str, ids: Vec<&mut String>) {
    let mut used = HashSet::new();
    let mut empty = Vec::new();
    for id in ids {
        let plain =
            !id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_alphanumeric());
        if plain && used.insert(id.clone()) {
            continue;
        }
        empty.push(id);
    }
    let mut free = (1..)
        .map(|n| format!("{letter}{n}"))
        .filter(|id| !used.contains(id));
    for id in empty {
        *id = free.next().unwrap_or_default();
    }
}

/// What can be done in a state, and the status it gives.
const ACTIONS: [(&str, &[&str], &str); 7] = [
    ("start", &["draft", "waiting"], "on"),
    ("recall", &["scheduled"], "draft"),
    ("pause", &["live"], "paused"),
    ("resume", &["paused"], "on"),
    ("end", &["live", "paused"], "ended"),
    (
        "cancel",
        &["draft", "scheduled", "live", "paused"],
        "cancelled",
    ),
    ("archive", &["ended", "cancelled"], "archived"),
];

impl Contest {
    /// draft, waiting, scheduled, live, paused, ended, cancelled or archived.
    pub fn state(&self, now: i64) -> &str {
        let over = parse_instant(&self.ends_at).is_some_and(|end| end <= now);
        match self.status.as_str() {
            "on" | "paused" if over => "ended",
            "on" if parse_instant(&self.starts_at).is_some_and(|start| start > now) => "scheduled",
            "on" => "live",
            other => other,
        }
    }

    /// Whether the public page shows it.
    pub fn open(&self, now: i64) -> bool {
        ["scheduled", "live", "paused", "ended"].contains(&self.state(now))
    }

    /// People win, not options; their entries are ranked.
    pub fn for_people(&self) -> bool {
        ["score", "draw"].contains(&self.winner.as_str())
    }

    pub fn question(&self, id: &str) -> Option<&Question> {
        self.questions.iter().find(|q| q.id == id)
    }

    pub fn most_points(&self) -> i64 {
        self.questions.iter().map(|q| q.points).sum()
    }

    /// Trims what was typed, gives questions and options their ids and drops what its kind has no use for.
    fn tidy(mut self) -> Self {
        let trim = |t: &mut String| *t = t.trim().to_owned();
        for t in [
            &mut self.name,
            &mut self.about,
            &mut self.rules,
            &mut self.consent,
            &mut self.news,
            &mut self.thanks,
        ] {
            trim(t);
        }
        if self.kind == "draw" {
            self.questions.clear();
        }
        for q in &mut self.questions {
            trim(&mut q.text);
            trim(&mut q.explain);
            for o in &mut q.options {
                trim(&mut o.text);
                trim(&mut o.image);
            }
            number("o", q.options.iter_mut().map(|o| &mut o.id).collect());
            if self.kind != "quiz" {
                (q.correct, q.points) = (0, 0);
                q.explain.clear();
            }
        }
        number("q", self.questions.iter_mut().map(|q| &mut q.id).collect());
        for r in &mut self.rewards {
            trim(&mut r.title);
            trim(&mut r.about);
        }
        if self.winner == "none" {
            self.rewards.clear();
        }
        self
    }

    fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        let mut check = |wrong: bool, key: &'static str, says: &'static str| {
            if wrong {
                out.push((key, says));
            }
        };
        check(
            self.name.is_empty() || longer(&self.name, 120),
            "name",
            "Give it a name of up to 120 characters",
        );
        check(
            longer(&self.about, 2000),
            "about",
            "Keep it under 2,000 characters",
        );
        check(
            longer(&self.rules, 10_000),
            "rules",
            "Keep the rules under 10,000 characters",
        );
        let (start, end) = (parse_instant(&self.starts_at), parse_instant(&self.ends_at));
        check(
            !self.starts_at.is_empty() && start.is_none(),
            "startsAt",
            "Pick a day and time",
        );
        check(
            !self.ends_at.is_empty() && end.is_none(),
            "endsAt",
            "Pick a day and time",
        );
        check(
            start.zip(end).is_some_and(|(s, e)| e <= s),
            "endsAt",
            "It has to end after it starts",
        );
        let wins: &[&str] = match self.kind.as_str() {
            "quiz" => &["score", "draw", "none"],
            "poll" => &["draw", "none"],
            "vote" | "rating" => &["options", "none"],
            "draw" => &["draw"],
            _ => &[],
        };
        check(wins.is_empty(), "kind", "Pick what it is");
        let said = wins.contains(&self.winner.as_str());
        check(
            !wins.is_empty() && !said,
            "winner",
            "Pick a way to win that suits it",
        );
        let most = match self.kind.as_str() {
            "quiz" => 1..=50,
            "poll" => 1..=20,
            "draw" => 0..=0,
            _ => 1..=1,
        };
        if !wins.is_empty() {
            let wrong = self.questions.iter().find_map(|q| q.problem(&self.kind));
            check(
                !most.contains(&self.questions.len()),
                "questions",
                "A quiz takes 1 to 50 questions, a poll 1 to 20, a vote or rating one",
            );
            check(wrong.is_some(), "questions", wrong.unwrap_or_default());
        }
        check(
            !(2..=10).contains(&self.scale),
            "scale",
            "Give 2 to 10 stars",
        );
        check(
            !(1..=100).contains(&self.winners),
            "winners",
            "Give a number from 1 to 100",
        );
        check(
            !["first", "quick", "share"].contains(&self.tie.as_str()),
            "tie",
            "Pick what happens with equal scores",
        );
        check(
            !(0..=100).contains(&self.draw_from),
            "drawFrom",
            "Give 0 to 100 percent",
        );
        let wrong = self.rewards.iter().find_map(|r| r.problem(self.winners));
        check(self.rewards.len() > 20, "rewards", "Use up to 20 rewards");
        check(wrong.is_some(), "rewards", wrong.unwrap_or_default());
        check(
            !["after", "end", "never"].contains(&self.results.as_str()),
            "results",
            "Pick when people see the results",
        );
        check(
            !["each", "end", "never"].contains(&self.reveal.as_str()),
            "reveal",
            "Pick when people see the right answers",
        );
        check(
            self.consent.is_empty() || longer(&self.consent, 400),
            "consent",
            "Say what people agree to in up to 400 characters",
        );
        check(
            longer(&self.news, 400),
            "news",
            "Keep it under 400 characters",
        );
        check(
            !(0..=MAX_ENTRIES).contains(&self.max_entries),
            "maxEntries",
            "Give a number from 0 to 50,000",
        );
        check(
            longer(&self.thanks, 500),
            "thanks",
            "Keep it under 500 characters",
        );
        out
    }
}

impl Question {
    fn problem(&self, kind: &str) -> Option<&'static str> {
        let few = if kind == "rating" { 1 } else { 2 };
        if self.text.is_empty() || longer(&self.text, 300) {
            return Some("Write each question in up to 300 characters");
        }
        if !(few..=50).contains(&self.options.len()) {
            return Some("Give 2 to 50 options, or 1 to 50 for a rating");
        }
        if self
            .options
            .iter()
            .any(|o| o.text.is_empty() || longer(&o.text, 200))
        {
            return Some("Write each option in up to 200 characters");
        }
        let https =
            |i: &str| i.is_empty() || (i.starts_with("https://") && crate::website::web_link(i));
        if self.options.iter().any(|o| !https(&o.image)) {
            return Some("A picture needs an https:// address");
        }
        if kind == "quiz" && self.correct >= self.options.len() {
            return Some("Mark the right answer of each question");
        }
        if kind == "quiz" && !(1..=1000).contains(&self.points) {
            return Some("A right answer counts 1 to 1,000 points");
        }
        longer(&self.explain, 500).then_some("Keep the explanation under 500 characters")
    }
}

// ---- Keeping them ----

pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<Row<Contest>> {
    store::get(records, org, id).await
}

/// People who are in: their address is confirmed and nobody took them out.
pub fn counted(contest: &str) -> Document {
    doc! { "data.contest": contest, "data.confirmed": true, "data.out": "" }
}

/// A contest for the team: its state, what can be done now, its people and its published version.
pub async fn shown(records: &Records, row: &Row<Contest>) -> ApiResult<Value> {
    let state = row.data.state(now_ms()).to_owned();
    let can = ACTIONS
        .iter()
        .filter(|(_, from, _)| from.contains(&state.as_str()));
    let mut v = row.json();
    v["can"] = can.map(|(a, _, _)| *a).collect();
    v["entries"] = json!(store::count::<play::Entry>(records, &row.org, counted(&row.id)).await?);
    let last = results::latest(records, &row.org, &results::about(&row.id)).await?;
    v["published"] = json!(last.map(|p| p.data.version));
    v["state"] = json!(state);
    Ok(v)
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut items = Vec::new();
    for row in store::find::<Contest>(records, org, doc! {}).await? {
        items.push(shown(records, &row).await?);
    }
    Ok(json!({ "items": items }))
}

/// Tells the other portals of a contest that is there or changed, without what only its makers know.
async fn tell(records: &Records, row: &Row<Contest>, what: &str, by: &str) -> ApiResult<()> {
    let c = &row.data;
    let values = json!({
        "name": c.name, "kind": c.kind, "status": c.state(now_ms()), "startsAt": c.starts_at, "endsAt": c.ends_at,
    });
    let data = json!({ "id": row.id, "title": c.name, "values": values, "changed": ["status"], "source": null });
    let kind = format!("marketing.contests.{what}");
    crate::common::tell(records, &row.org, &kind, by, data).await
}

/// Creates a contest as a draft, or changes one. Once somebody took part, its questions and who wins stay as they are.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: Contest,
    rev: Option<i64>,
    by: &str,
) -> ApiResult<Value> {
    let mut next = input.tidy();
    let problems = next.problems();
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let Some(id) = id else {
        if store::count::<Contest>(records, org, doc! {}).await? >= MAX_CONTESTS {
            return Err(refuse("Delete old contests first: 500 are kept."));
        }
        next.status = "draft".into();
        let row = store::add(records, org, next, by).await?;
        tell(records, &row, "created", by).await?;
        return shown(records, &row).await;
    };
    let mut row = get(records, org, id).await?;
    store::fresh(&row, rev)?;
    if row.data.status == "waiting" {
        return Err(asks::waits());
    }
    if results::latest(records, org, &results::about(id))
        .await?
        .is_some()
    {
        return Err(conflict(
            "Its results are published. Copy it to play again.",
        ));
    }
    let of = |c: &Contest| {
        (
            c.kind.clone(),
            c.questions.clone(),
            c.scale,
            c.winner.clone(),
            c.tie.clone(),
            c.draw_from,
        )
    };
    let any = store::count::<play::Entry>(records, org, doc! { "data.contest": id }).await?;
    if any > 0 && of(&next) != of(&row.data) {
        return Err(conflict(
            "People have taken part: its questions and how somebody wins stay as they are. Copy it to change them.",
        ));
    }
    next.status.clone_from(&row.data.status);
    row.data = next;
    let row = store::put(records, &row).await?;
    tell(records, &row, "updated", by).await?;
    shown(records, &row).await
}

/// Members write drafts; what people can see is for owners and admins.
pub async fn may_change(records: &Records, org: &str, id: &str, who: &Viewer) -> ApiResult<()> {
    let row = get(records, org, id).await?;
    if who.manager || ["draft", "waiting"].contains(&row.data.status.as_str()) {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "Only an owner or admin changes a contest that is or was open. Copy it and ask for approval.",
    ))
}

const OVER: &str = "Its last day is over. Change the dates first.";

/// start, recall (back to draft before it opens), pause, resume, end, cancel or archive.
pub async fn act(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    by: &str,
) -> ApiResult<Value> {
    let now = now_ms();
    let mut row = get(records, org, id).await?;
    let state = row.data.state(now).to_owned();
    let Some((_, from, to)) = ACTIONS.iter().find(|(a, _, _)| *a == action) else {
        return Err(refuse(
            "Start, recall, pause, resume, end, cancel or archive it.",
        ));
    };
    if state == "waiting" && action != "start" {
        return Err(asks::waits());
    }
    if !from.contains(&state.as_str()) {
        return Err(conflict(format!(
            "You cannot {action} a contest that is {state}."
        )));
    }
    row.data.status = (*to).into();
    if action == "start" && row.data.state(now) == "ended" {
        return Err(refuse(OVER));
    }
    if action == "end" {
        row.data.ends_at = instant(now);
    }
    let row = store::put(records, &row).await?;
    if state == "waiting" {
        asks::close(records, org, ("work", id), "approved", "Started", by).await?;
    }
    tell(records, &row, "updated", by).await?;
    shown(records, &row).await
}

/// Sends a draft to the approval queue; nobody changes it until somebody decided.
pub async fn ask(
    records: &Records,
    org: &str,
    id: &str,
    reviewer: &str,
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    let mut row = get(records, org, id).await?;
    if row.data.status != "draft" {
        return Err(conflict("Only a draft can be sent for approval."));
    }
    let c = &row.data;
    if parse_instant(&c.ends_at).is_some_and(|end| end <= now_ms()) {
        return Err(refuse(OVER));
    }
    let request = Ask {
        kind: START,
        title: format!("Contest: {}", c.name),
        reviewer,
        details: format!("{note}\n\n{}", c.about),
        about: vec![("work", id.to_owned())],
    };
    asks::open(records, org, request, by).await?;
    row.data.status = "waiting".into();
    let row = store::put(records, &row).await?;
    shown(records, &row).await
}

/// What a decided request does: approved opens the contest, anything else makes it a draft again.
pub async fn decided(
    records: &Records,
    org: &str,
    id: &str,
    decision: &str,
    by: &str,
) -> ApiResult<Value> {
    let yes = decision == "approved";
    let Some(mut row) = store::seek::<Contest>(records, org, id).await? else {
        return if yes {
            Err(asks::gone("This contest"))
        } else {
            Ok(Value::Null)
        };
    };
    if row.data.status != "waiting" {
        return Ok(Value::Null);
    }
    if yes {
        return act(records, org, id, "start", by).await;
    }
    row.data.status = "draft".into();
    let row = store::put(records, &row).await?;
    shown(records, &row).await
}

/// A copy to work on: a draft without dates.
pub async fn copy(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let c = blank(get(records, org, id).await?.data);
    let name: String = c.name.chars().take(110).collect();
    let next = Contest {
        name: format!("{name} (copy)"),
        ..c
    };
    save(records, org, None, next, None, by).await
}

fn blank(c: Contest) -> Contest {
    Contest {
        status: "draft".into(),
        starts_at: String::new(),
        ends_at: String::new(),
        ..c
    }
}

/// Deletes a contest with its entries and published results. The points people got stay in their history.
pub async fn forget(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let row = get(records, org, id).await?;
    match row.data.state(now_ms()) {
        "live" | "paused" => return Err(conflict("It is open now. End or cancel it first.")),
        "waiting" => return Err(asks::waits()),
        _ => {}
    }
    store::remove(records, org, ENTRIES, doc! { "data.contest": id }).await?;
    store::remove(
        records,
        org,
        PUBLISHED,
        doc! { "data.about": results::about(id) },
    )
    .await?;
    store::remove(records, org, CONTESTS, doc! { "_id": id }).await?;
    tell(records, &row, "deleted", by).await?;
    Ok(json!({ "removed": row.data.name }))
}

// ---- Templates ----

pub async fn templates(records: &Records, org: &str) -> ApiResult<Value> {
    let all: Vec<Row<Template>> = store::find(records, org, doc! {}).await?;
    Ok(json!({ "items": all.iter().map(Row::json).collect::<Vec<_>>() }))
}

/// Keeps a contest as a template, or changes one.
pub async fn save_template(
    records: &Records,
    org: &str,
    id: Option<&str>,
    name: &str,
    contest: Contest,
    by: &str,
) -> ApiResult<Value> {
    let name = name.trim().to_owned();
    let contest = blank(contest.tidy());
    let mut problems = contest.problems();
    if name.is_empty() || longer(&name, 120) {
        problems.push((
            "template",
            "Give the template a name of up to 120 characters",
        ));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let data = Template { name, contest };
    let row = if let Some(id) = id {
        let row: Row<Template> = store::get(records, org, id).await?;
        store::put(records, &Row { data, ..row }).await?
    } else {
        if store::count::<Template>(records, org, doc! {}).await? >= MAX_TEMPLATES {
            return Err(refuse("Delete old templates first: 100 are kept."));
        }
        store::add(records, org, data, by).await?
    };
    Ok(row.json())
}

pub async fn forget_template(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let row: Row<Template> = store::get(records, org, id).await?;
    store::remove(records, org, TEMPLATES, doc! { "_id": id }).await?;
    Ok(json!({ "removed": row.data.name }))
}
