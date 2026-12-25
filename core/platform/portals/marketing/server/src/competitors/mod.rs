//! Competitors: who they are, their figures over time (by hand, or from the organization's own places and web search in
//! the Integrations portal), how the organization does next to them, and what to do about it. The first page of a
//! competitor's website is opened only when a manager asks for a check (`site.rs`); a search provider answers the rest.

mod advice;
mod api;
mod find;
mod score;
mod site;

pub use advice::{ANALYSES, SUGGESTIONS, prompts};
pub use api::{router, tools};
pub use find::{CANDIDATES, CONNECT, ask as search, run};
pub use site::SITES;

use crate::common::{SNAPSHOTS, every, fields, settings};
use crate::links::normalize_domain;
use crate::store::{self, Kept, Row};
use crate::util::{DAY_MS, day_key, day_start, now_ms, num, parse_instant, round1, text};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use score::{Facts, Weights};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The businesses on the list.
pub const COMPETITORS: &str = "_competitors";
/// One document per competitor, network and day.
pub const FIGURES: &str = "_competitor_figures";
/// Pages of a competitor's website a web search showed.
pub const PAGES: &str = "_competitor_pages";
/// Networks of the figures that do not come from a social account.
pub const PLACE: &str = "google";
pub const SITE: &str = "web";
const MAX: usize = 50;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct Competitor {
    pub name: String,
    /// The organization itself, for the comparison.
    pub own: bool,
    /// active, paused (no refresh) or archived (not compared).
    pub status: String,
    pub category: String,
    /// Its website's address.
    pub website: String,
    /// City or area, which makes a places search find the right one.
    pub place: String,
    pub accounts: Vec<Account>,
    pub note: String,
    #[schemars(skip)]
    pub maps_url: String,
    #[schemars(skip)]
    pub refreshed_at: Option<i64>,
    /// What went wrong with the last refresh.
    #[schemars(skip)]
    pub problem: String,
}

/// A public account of a competitor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Account {
    /// A network id: instagram, facebook, youtube, linkedin, x, threads.
    pub network: String,
    /// Its name there, or the address of its page.
    pub handle: String,
}

impl Kept for Competitor {
    const COLL: &'static str = COMPETITORS;
    const GONE: &'static str = "This competitor no longer exists.";
}

impl Competitor {
    pub fn host(&self) -> Option<String> {
        normalize_domain(&self.website)
    }
    pub fn archived(&self) -> bool {
        self.status == "archived"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Setup {
    pub weights: Weights,
    /// Refresh by itself with the connected searches.
    pub auto: bool,
    /// Days between two refreshes, 1 to 30.
    pub refresh_days: i64,
    /// What the organization is and where, for the search of new competitors ("cafes", "Pune").
    pub what: String,
    pub area: String,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            weights: Weights::default(),
            auto: true,
            refresh_days: 7,
            what: String::new(),
            area: String::new(),
        }
    }
}

pub async fn setup(records: &Records, org: &str) -> ApiResult<Setup> {
    settings(records, org, "competitors").await
}

async fn store_setup(records: &Records, org: &str, s: Setup, by: &str) -> ApiResult<Setup> {
    let mut problems = Vec::new();
    if s.weights.all().iter().any(|w| !(0..=10).contains(w)) {
        problems.push(("weights", "Give each part a weight from 0 to 10"));
    } else if s.weights.all().iter().all(|w| *w == 0) {
        problems.push(("weights", "At least one part has to count"));
    }
    if !(1..=30).contains(&s.refresh_days) {
        problems.push(("refreshDays", "Refresh every 1 to 30 days"));
    }
    if s.what.chars().count() > 120 || s.area.chars().count() > 120 {
        problems.push(("what", "Keep it under 120 characters"));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    crate::common::keep_settings(records, org, "competitors", &s, by).await?;
    Ok(s)
}

/// What a form or a tool sends for a competitor.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Input {
    pub name: String,
    /// True for the organization itself; there is one.
    pub own: bool,
    /// active (default), paused or archived.
    pub status: String,
    pub category: String,
    pub website: String,
    /// City or area.
    pub place: String,
    pub accounts: Vec<Account>,
    pub note: String,
    /// The revision the change started from.
    pub rev: Option<i64>,
}

/// The networks an account may be on: those of the portal's own accounts.
fn networks(records: &Records) -> ApiResult<Vec<String>> {
    Ok(records
        .module("channels")?
        .fields
        .iter()
        .find(|f| f.key == "network")
        .map(|f| f.options.iter().map(|o| o.value.clone()).collect())
        .unwrap_or_default())
}

/// Checks an input against the others and puts it on `c`.
async fn apply(
    records: &Records,
    org: &str,
    id: Option<&str>,
    mut c: Competitor,
    i: &Input,
) -> ApiResult<Competitor> {
    let mut problems: Vec<(&str, String)> = Vec::new();
    let name = i.name.trim();
    if !(1..=120).contains(&name.chars().count()) {
        problems.push(("name", "Give it a name of up to 120 characters".into()));
    }
    let status = if i.status.is_empty() {
        "active"
    } else {
        &i.status
    };
    if !["active", "paused", "archived"].contains(&status) {
        problems.push(("status", "Pick active, paused or archived".into()));
    }
    let site = i.website.trim();
    let website = if site.is_empty() || site.contains("://") {
        site.to_owned()
    } else {
        format!("https://{site}")
    };
    // A plain http address is fine here, nobody is sent there; everything else a link may not be, this may not be.
    let secure = website.replacen("http://", "https://", 1);
    if !website.is_empty() && crate::links::classify(&secure, &[], &[]).is_err() {
        problems.push(("website", "Give the address of its website".into()));
    }
    let known = networks(records)?;
    let accounts: Vec<Account> = i
        .accounts
        .iter()
        .map(|a| Account {
            network: a.network.trim().into(),
            handle: a.handle.trim().into(),
        })
        .filter(|a| !a.handle.is_empty())
        .collect();
    if accounts
        .iter()
        .any(|a| !known.contains(&a.network) || a.handle.chars().count() > 300)
    {
        problems.push(("accounts", "Pick the network of each account".into()));
    }
    if [&i.category, &i.place]
        .iter()
        .any(|t| t.chars().count() > 120)
    {
        problems.push(("place", "Keep it under 120 characters".into()));
    }
    if i.note.chars().count() > 2000 {
        problems.push(("note", "Keep the note under 2,000 characters".into()));
    }
    let all = store::find::<Competitor>(records, org, doc! {}).await?;
    let host = normalize_domain(&website);
    for o in all.iter().filter(|o| Some(o.id.as_str()) != id) {
        if o.data.name.to_lowercase() == name.to_lowercase() {
            problems.push(("name", format!("{} is on the list already", o.data.name)));
        }
        if host.is_some() && o.data.host() == host {
            problems.push(("website", format!("This is the website of {}", o.data.name)));
        }
        if i.own && o.data.own {
            problems.push((
                "own",
                format!("{} is your own business already", o.data.name),
            ));
        }
    }
    if id.is_none() && all.len() >= MAX {
        problems.push(("name", "The list holds at most 50 businesses".into()));
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    c.name = name.into();
    c.own = i.own;
    c.status = status.into();
    c.category = i.category.trim().into();
    c.website = website;
    c.place = i.place.trim().into();
    c.accounts = accounts;
    c.note = i.note.trim().into();
    Ok(c)
}

async fn create(records: &Records, org: &str, i: &Input, by: &str) -> ApiResult<Row<Competitor>> {
    let c = apply(records, org, None, Competitor::default(), i).await?;
    store::add(records, org, c, by).await
}

async fn change(records: &Records, org: &str, id: &str, i: &Input) -> ApiResult<Row<Competitor>> {
    let mut row = store::get::<Competitor>(records, org, id).await?;
    store::fresh(&row, i.rev)?;
    row.data = apply(records, org, Some(id), row.data, i).await?;
    store::put(records, &row).await
}

/// A competitor and everything kept about it.
async fn forget(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let row = store::get::<Competitor>(records, org, id).await?;
    for coll in [FIGURES, PAGES] {
        store::remove(records, org, coll, doc! { "competitor": id }).await?;
    }
    for coll in [ANALYSES, SUGGESTIONS, SITES] {
        store::remove(records, org, coll, doc! { "data.competitor": id }).await?;
    }
    store::remove(records, org, Competitor::COLL, doc! { "_id": id }).await?;
    Ok(json!({ "removed": row.data.name }))
}

// ---- Figures ----

/// Figures of one network on one day, as a person reads them off the public page.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Figures {
    /// A network id, or "google" for its ratings.
    pub network: String,
    /// The day they were read (YYYY-MM-DD); today when empty.
    pub day: String,
    pub followers: Option<f64>,
    /// Likes, comments and shares of a usual post as a percentage of followers.
    pub engagement: Option<f64>,
    pub posts_per_week: Option<f64>,
    pub rating: Option<f64>,
    pub reviews: Option<f64>,
}

impl Figures {
    fn set(&self) -> Document {
        let mut d = Document::new();
        for (k, v) in [
            ("followers", self.followers),
            ("engagement", self.engagement),
            ("postsPerWeek", self.posts_per_week),
            ("rating", self.rating),
            ("reviews", self.reviews),
        ] {
            if let Some(n) = v {
                d.insert(k, n);
            }
        }
        d
    }

    fn problems(&self, known: &[String], today: &str) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if self.network != PLACE && !known.contains(&self.network) {
            out.push(("network", "Pick the network"));
        }
        if !self.day.is_empty()
            && (!portal_engine::values::is_date(&self.day) || self.day.as_str() > today)
        {
            out.push(("day", "Pick today or a day before"));
        }
        let within = |v: Option<f64>, max: f64| v.is_none_or(|n| (0.0..=max).contains(&n));
        for (k, v, max, message) in [
            ("followers", self.followers, 1e10, "Give a number from 0"),
            ("reviews", self.reviews, 1e9, "Give a number from 0"),
            (
                "engagement",
                self.engagement,
                100.0,
                "Give a percentage from 0 to 100",
            ),
            (
                "postsPerWeek",
                self.posts_per_week,
                500.0,
                "Give a number from 0 to 500",
            ),
            ("rating", self.rating, 5.0, "Give a rating from 0 to 5"),
        ] {
            if !within(v, max) {
                out.push((k, message));
            }
        }
        if self.set().is_empty() {
            out.push(("followers", "Give at least one figure"));
        }
        out
    }
}

async fn keep_figures(
    records: &Records,
    org: &str,
    id: &str,
    network: &str,
    day: &str,
    mut set: Document,
) -> ApiResult<()> {
    set.extend(doc! { "orgId": org, "competitor": id, "network": network, "day": day });
    records
        .db
        .collection::<Document>(FIGURES)
        .update_one(
            doc! { "_id": format!("{org}:{id}:{network}:{day}") },
            doc! { "$set": set },
        )
        .upsert(true)
        .await?;
    Ok(())
}

async fn by_hand(records: &Records, org: &str, id: &str, f: &Figures) -> ApiResult<Value> {
    store::get::<Competitor>(records, org, id).await?;
    let offset = crate::api_planner::clock(records, org).await?;
    let today = day_key(now_ms(), offset);
    let problems = f.problems(&networks(records)?, &today);
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let day = if f.day.is_empty() { &today } else { &f.day };
    keep_figures(records, org, id, &f.network, day, f.set()).await?;
    detail(records, org, id).await
}

/// The figures of an organization's competitors, oldest first, by competitor.
async fn history(records: &Records, org: &str) -> ApiResult<BTreeMap<String, Vec<Document>>> {
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(FIGURES)
        .find(doc! { "orgId": org })
        .sort(doc! { "day": 1, "network": 1 })
        .await?
        .try_collect()
        .await?;
    let mut by: BTreeMap<String, Vec<Document>> = BTreeMap::new();
    for d in docs {
        by.entry(d.get_str("competitor").unwrap_or_default().to_owned())
            .or_default()
            .push(d);
    }
    Ok(by)
}

/// The last known value of a figure of one network.
fn latest(rows: &[&Document], key: &str) -> Option<f64> {
    rows.iter().rev().find_map(|d| d.get_f64(key).ok())
}

/// What the kept figures say: followers and posts add up over the networks, the rates are weighted by followers.
fn facts_of(rows: &[Document]) -> Facts {
    let mut by: BTreeMap<&str, Vec<&Document>> = BTreeMap::new();
    for d in rows {
        by.entry(d.get_str("network").unwrap_or_default())
            .or_default()
            .push(d);
    }
    let social: Vec<_> = by
        .iter()
        .filter(|(n, _)| ![PLACE, SITE].contains(n))
        .map(|(_, rows)| {
            let points: Vec<(i64, f64)> = rows
                .iter()
                .filter_map(|d| {
                    Some((
                        day_start(d.get_str("day").ok()?, 0)?,
                        d.get_f64("followers").ok()?,
                    ))
                })
                .collect();
            Reading {
                followers: latest(rows, "followers"),
                engagement: latest(rows, "engagement"),
                posts: latest(rows, "postsPerWeek"),
                growth: score::growth(&points),
            }
        })
        .collect();
    let of = |n: &str, key: &str| by.get(n).and_then(|rows| latest(rows, key));
    Facts {
        rating: of(PLACE, "rating"),
        reviews: of(PLACE, "reviews"),
        pages: of(SITE, "pages"),
        ..together(&social)
    }
}

/// The figures of one social account.
#[derive(Default)]
struct Reading {
    followers: Option<f64>,
    engagement: Option<f64>,
    posts: Option<f64>,
    growth: Option<f64>,
}

fn together(accounts: &[Reading]) -> Facts {
    let sum = |of: fn(&Reading) -> Option<f64>| {
        let known: Vec<f64> = accounts.iter().filter_map(of).collect();
        (!known.is_empty()).then(|| round1(known.iter().sum()))
    };
    let mean = |of: fn(&Reading) -> Option<f64>| {
        let (mut total, mut weight) = (0.0, 0.0);
        for a in accounts {
            if let Some(v) = of(a) {
                let w = a.followers.unwrap_or(0.0).max(1.0);
                total += v * w;
                weight += w;
            }
        }
        (weight > 0.0).then(|| crate::util::round2(total / weight))
    };
    Facts {
        followers: sum(|a| a.followers),
        posts_per_week: sum(|a| a.posts),
        engagement: mean(|a| a.engagement),
        growth: mean(|a| a.growth),
        ..Facts::default()
    }
}

/// The organization's own social figures: its accounts, their daily counts and the posts it published.
async fn own_facts(records: &Records, org: &str, now: i64) -> ApiResult<Facts> {
    let days: Vec<Document> = records
        .db
        .collection::<Document>(SNAPSHOTS)
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    let posts = every(records, org, "posts").await?;
    let mut accounts = Vec::new();
    for c in every(records, org, "channels").await? {
        let Some(network) = text(&c.values, "network") else {
            continue;
        };
        let followers = num(&c.values, "followers");
        let points: Vec<(i64, f64)> = days
            .iter()
            .filter(|d| d.get_str("account").is_ok_and(|a| a == c.id))
            .filter_map(|d| {
                let n = d.get("followers").and_then(|b| match b {
                    Bson::Double(n) => Some(*n),
                    _ => None,
                })?;
                Some((day_start(d.get_str("day").ok()?, 0)?, n))
            })
            .collect();
        let recent: Vec<f64> = posts
            .iter()
            .filter(|p| text(&p.values, "network").as_deref() == Some(&network))
            .filter(|p| text(&p.values, "status").as_deref() == Some("published"))
            .filter(|p| {
                text(&p.values, "publishedAt")
                    .and_then(|t| parse_instant(&t))
                    .is_some_and(|t| now - t <= 28 * DAY_MS)
            })
            .map(|p| crate::planner::engagement(&p.values))
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let count = recent.len() as f64;
        accounts.push(Reading {
            followers,
            posts: (count > 0.0).then(|| round1(count / 4.0)),
            engagement: followers
                .filter(|n| *n > 0.0 && count > 0.0)
                .map(|n| recent.iter().sum::<f64>() / count / n * 100.0),
            growth: score::growth(&points),
        });
    }
    Ok(together(&accounts))
}

// ---- The comparison ----

/// One business with its figures and scores.
struct Standing {
    row: Row<Competitor>,
    facts: Facts,
    parts: [Option<f64>; 6],
    score: Option<f64>,
    rank: Option<usize>,
}

fn named(parts: &[Option<f64>; 6]) -> Value {
    score::DIMENSIONS
        .iter()
        .zip(parts)
        .map(|((id, _), p)| ((*id).to_owned(), json!(p)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

impl Standing {
    fn json(&self) -> Value {
        let mut v = self.row.json();
        v["refreshedAt"] = json!(self.row.data.refreshed_at.map(crate::util::instant));
        v["facts"] = self.facts.json();
        v["parts"] = named(&self.parts);
        v["score"] = json!(self.score);
        v["rank"] = json!(self.rank);
        v
    }
}

/// Every business with its scores, the best first; those without a score and the archived ones last, without a rank.
async fn standings(records: &Records, org: &str, s: &Setup) -> ApiResult<Vec<Standing>> {
    let mut figures = history(records, org).await?;
    let mut all = Vec::new();
    for row in store::find::<Competitor>(records, org, doc! {}).await? {
        let mut facts = facts_of(&figures.remove(&row.id).unwrap_or_default());
        if row.data.own {
            let mine = own_facts(records, org, now_ms()).await?;
            facts.followers = mine.followers.or(facts.followers);
            facts.engagement = mine.engagement.or(facts.engagement);
            facts.posts_per_week = mine.posts_per_week.or(facts.posts_per_week);
            facts.growth = mine.growth.or(facts.growth);
        }
        all.push((row, facts));
    }
    let most = |of: fn(&Facts) -> Option<f64>| {
        all.iter()
            .filter(|(r, _)| !r.data.archived())
            .filter_map(|(_, f)| of(f))
            .fold(0.0, f64::max)
    };
    let biggest = (most(|f| f.followers), most(|f| f.pages));
    let mut out: Vec<Standing> = all
        .into_iter()
        .map(|(row, facts)| {
            let parts = score::parts(&facts, biggest);
            Standing {
                score: score::overall(&parts, &s.weights),
                row,
                facts,
                parts,
                rank: None,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a.row
            .data
            .archived()
            .cmp(&b.row.data.archived())
            .then(b.score.unwrap_or(-1.0).total_cmp(&a.score.unwrap_or(-1.0)))
            .then(a.row.data.name.cmp(&b.row.data.name))
    });
    let mut place = 0;
    for x in &mut out {
        if x.score.is_some() && !x.row.data.archived() {
            place += 1;
            x.rank = Some(place);
        }
    }
    Ok(out)
}

/// The mean of each part over the competitors that have one.
fn average(all: &[Standing]) -> [Option<f64>; 6] {
    std::array::from_fn(|i| {
        let known: Vec<f64> = all
            .iter()
            .filter(|x| !x.row.data.own && !x.row.data.archived())
            .filter_map(|x| x.parts[i])
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let n = known.len() as f64;
        (n > 0.0).then(|| round1(known.iter().sum::<f64>() / n))
    })
}

/// What moved in the last 30 days: followers by a percent or more, the rating, and new pages on a website.
async fn changes(records: &Records, org: &str, all: &[Standing]) -> ApiResult<Vec<Value>> {
    let since = now_ms() - 30 * DAY_MS;
    let first_day = day_key(since, 0);
    let figures = history(records, org).await?;
    let mut out = Vec::new();
    for x in all.iter().filter(|x| !x.row.data.archived()) {
        let who = |kind: &str| json!({ "id": x.row.id, "name": x.row.data.name, "kind": kind });
        if let Some(g) = x.facts.growth.filter(|g| g.abs() >= 1.0) {
            let mut v = who("followers");
            v["value"] = json!(g);
            out.push(v);
        }
        let ratings: Vec<f64> = figures
            .get(&x.row.id)
            .into_iter()
            .flatten()
            .filter(|d| d.get_str("day").unwrap_or_default() >= first_day.as_str())
            .filter_map(|d| d.get_f64("rating").ok())
            .collect();
        if let (Some(from), Some(to)) = (ratings.first(), ratings.last())
            && (from - to).abs() >= 0.05
        {
            let mut v = who("rating");
            v["from"] = json!(from);
            v["to"] = json!(to);
            out.push(v);
        }
        // What the first look found is not new.
        let fresh = records
            .db
            .collection::<Document>(PAGES)
            .count_documents(doc! {
                "orgId": org, "competitor": &x.row.id, "first": { "$gte": since.max(x.row.at + DAY_MS) },
            })
            .await?;
        if fresh > 0 {
            let mut v = who("pages");
            v["value"] = json!(fresh);
            out.push(v);
        }
    }
    Ok(out)
}

/// The dashboard: everybody by score, each part next to the average and the best, what moved, and the open suggestions.
pub async fn board(records: &Records, org: &str) -> ApiResult<Value> {
    let s = setup(records, org).await?;
    let all = standings(records, org, &s).await?;
    let open = advice::open(records, org).await?;
    let mean = average(&all);
    let own = all.iter().find(|x| x.row.data.own);
    let parts: Vec<Value> = score::DIMENSIONS
        .iter()
        .enumerate()
        .map(|(i, (id, label))| {
            let best = all
                .iter()
                .filter(|x| !x.row.data.archived() && x.parts[i].is_some())
                .max_by(|a, b| a.parts[i].unwrap_or(0.0).total_cmp(&b.parts[i].unwrap_or(0.0)));
            json!({
                "id": id, "label": label, "weight": s.weights.all()[i], "own": own.and_then(|x| x.parts[i]), "average": mean[i],
                "best": best.and_then(|x| x.parts[i]), "bestName": best.map(|x| &x.row.data.name),
            })
        })
        .collect();
    let refreshed = all.iter().filter_map(|x| x.row.data.refreshed_at).max();
    Ok(json!({
        "items": all.iter().map(Standing::json).collect::<Vec<_>>(),
        "own": own.map(|x| &x.row.id),
        "parts": parts,
        "changes": changes(records, org, &all).await?,
        "openSuggestions": open,
        "refreshedAt": refreshed.map(crate::util::instant),
    }))
}

/// One business: its scores next to the organization's own and the average, its figures over time, its pages, what AI
/// said and what was suggested.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    store::get::<Competitor>(records, org, id).await?;
    let s = setup(records, org).await?;
    let all = standings(records, org, &s).await?;
    let mean = named(&average(&all));
    let own = all.iter().find(|x| x.row.data.own).map(|x| named(&x.parts));
    let figures: Vec<Value> = history(records, org)
        .await?
        .remove(id)
        .unwrap_or_default()
        .iter()
        .map(|d| {
            let n = |k: &str| d.get_f64(k).ok();
            json!({
                "network": d.get_str("network").unwrap_or_default(), "day": d.get_str("day").unwrap_or_default(), "followers": n("followers"),
                "engagement": n("engagement"), "postsPerWeek": n("postsPerWeek"), "rating": n("rating"), "reviews": n("reviews"), "pages": n("pages"),
            })
        })
        .collect();
    let pages: Vec<Document> = records
        .db
        .collection::<Document>(PAGES)
        .find(doc! { "orgId": org, "competitor": id })
        .sort(doc! { "first": -1, "link": 1 })
        .limit(100)
        .await?
        .try_collect()
        .await?;
    let pages: Vec<Value> = pages
        .iter()
        .map(|d| {
            let t = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
            json!({ "link": t("link"), "title": t("title"), "snippet": t("snippet"), "firstSeen": d.get_i64("first").ok().map(crate::util::instant) })
        })
        .collect();
    let of = doc! { "data.competitor": id };
    let ours = all
        .iter()
        .find(|x| x.row.data.own)
        .map(|x| x.row.id.as_str());
    Ok(json!({
        "site": site::view(records, org, id, ours).await?,
        "competitor": all.iter().find(|x| x.row.id == id).map(Standing::json),
        "average": mean, "own": own, "figures": figures, "pages": pages,
        "analyses": advice::analyses(records, org, id).await?,
        "suggestions": advice::suggestions(records, org, of).await?,
    }))
}

#[cfg(test)]
mod tests;
