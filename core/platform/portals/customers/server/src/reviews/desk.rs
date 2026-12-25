//! The team's API of reviews (`/api/o/{org}/customers/…`), the same work as MCP tools, and the figures of the page.
//! Members read, answer, and take care of complaints; owners and admins tie places to Google and set the rules.

use super::complaints::{self, Change, Heard};
use super::{Import, ReviewRules, Written, ai, google, google_link, links};
use crate::kit::{Desk, Get, find, invalid, local_text, must, now_ms, rules_route};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::calendar::shift_month;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/customers/{path}");
    Router::new()
        .route(&at("reviews/rules"), rules_route::<ReviewRules>())
        .route(&at("reviews/figures"), get(figures_page))
        .route(&at("reviews/written"), post(written))
        .route(&at("reviews/import"), post(import))
        .route(&at("reviews/sort"), post(sort))
        .route(&at("reviews/one/{id}/draft"), post(save_draft))
        .route(&at("reviews/one/{id}/suggest"), post(suggest))
        .route(&at("reviews/one/{id}/reply"), post(reply))
        .route(&at("reviews/one/{id}/close"), post(close))
        .route(&at("review-links"), get(link_list))
        .route(&at("google/places"), get(google_places))
        .route(&at("places/{id}/google"), post(connect))
        .route(&at("places/{id}/read"), post(read))
        .route(&at("complaints"), post(hear))
        .route(&at("complaints/{id}"), post(change))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Asked {
    /// Id of a place; every place when left out.
    pub place: String,
    /// How many months back, 1 to 24 (12 when left out).
    pub months: Option<u32>,
}

/// How many, and their stars together.
#[derive(Default, Clone, Copy)]
struct Tally {
    n: u32,
    stars: f64,
}

impl Tally {
    fn add(&mut self, stars: f64) {
        self.n += 1;
        self.stars += stars;
    }

    fn average(self) -> Option<f64> {
        (self.n > 0).then(|| (self.stars / f64::from(self.n) * 100.0).round() / 100.0)
    }
}

/// Reviews by month, place, theme and feeling.
pub async fn figures(records: &Records, org: &str, a: &Asked) -> ApiResult<Value> {
    let months = i64::from(a.months.unwrap_or(12));
    if !(1..=24).contains(&months) {
        return Err(invalid("months", "Use 1 to 24."));
    }
    let now = local_text(records, org, now_ms()).await;
    let from = shift_month(&now[..7], 1 - months);
    let mut by_month: BTreeMap<String, Tally> = (0..months)
        .map(|n| (shift_month(&from, n), Tally::default()))
        .collect();
    let mut all = Tally::default();
    let (mut stars, mut answered) = ([0_u32; 5], 0_u32);
    let mut places: BTreeMap<String, (Tally, u32)> = BTreeMap::new();
    let mut themes: BTreeMap<String, [u32; 3]> = BTreeMap::new();
    let mut feelings: BTreeMap<String, u32> = BTreeMap::new();
    for r in find(
        records,
        org,
        "reviews",
        json!({ "at": { "$gte": format!("{from}-01") } }),
    )
    .await?
    {
        let rating = r.f("rating");
        let here = places.entry(r.s("place").to_owned()).or_default();
        here.0.add(rating);
        here.1 += u32::from(["new", "draft", "failed"].contains(&r.s("status")));
        if !a.place.is_empty() && r.s("place") != a.place {
            continue;
        }
        all.add(rating);
        by_month
            .entry(r.s("at")[..7].to_owned())
            .or_default()
            .add(rating);
        stars[(rating.clamp(1.0, 5.0) as usize) - 1] += 1;
        answered += u32::from(r.s("status") == "answered");
        let feeling = r.s("sentiment");
        *feelings.entry(feeling.to_owned()).or_default() += 1;
        let column = ["positive", "mixed", "negative"]
            .iter()
            .position(|f| *f == feeling);
        for theme in r.list("themes") {
            themes.entry(theme).or_default()[column.unwrap_or(1)] += 1;
        }
    }
    let mut open: BTreeMap<String, u32> = BTreeMap::new();
    let waiting = json!({ "status": { "$in": ["new", "working"] } });
    for c in find(records, org, "complaints", waiting).await? {
        *open.entry(c.s("place").to_owned()).or_default() += 1;
    }
    let named = find(records, org, "places", json!({})).await?;
    let named = named.iter().map(|p| {
        let (t, waiting) = places.get(&p.id).copied().unwrap_or_default();
        json!({ "id": p.id, "name": p.s("name"), "reviews": t.n, "average": t.average(), "toAnswer": waiting,
            "complaints": open.get(&p.id).copied().unwrap_or_default() })
    });
    let mut themes: Vec<Value> = themes
        .into_iter()
        .map(|(theme, [good, mixed, bad])| {
            json!({ "theme": theme, "reviews": good + mixed + bad, "positive": good, "mixed": mixed, "negative": bad })
        })
        .collect();
    themes.sort_by_key(|t| std::cmp::Reverse(t["reviews"].as_u64()));
    let by_month = by_month
        .into_iter()
        .map(|(month, t)| json!({ "month": month, "reviews": t.n, "average": t.average() }));
    Ok(json!({
        "reviews": all.n, "average": all.average(), "answered": answered, "stars": stars, "feelings": feelings, "themes": themes,
        "months": by_month.collect::<Vec<_>>(), "places": named.collect::<Vec<_>>(),
    }))
}

/// Review links with their place, where they lead, and what happened on them.
pub async fn link_page(records: &Records, org: &str) -> ApiResult<Value> {
    let counts = links::totals(records, org).await?;
    let places = find(records, org, "places", json!({})).await?;
    let mut all = find(records, org, "review-links", json!({})).await?;
    all.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    let none = json!({ "scans": 0, "stars": 0, "google": 0, "private": 0 });
    let rows = all.iter().map(|l| {
        let place = places.iter().find(|p| p.id == l.s("place"));
        json!({
            "id": l.id, "name": l.s("name"), "code": l.s("code"), "active": l.yes("active") && place.is_some(),
            "place": place.map(|p| p.s("name")), "google": place.map(google_link).unwrap_or_default(),
            "counts": counts.get(&l.id).unwrap_or(&none),
        })
    });
    Ok(json!({ "links": rows.collect::<Vec<_>>() }))
}

async fn figures_page(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(a): Query<Asked>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(figures(&st.records, &org, &a).await?))
}

async fn link_list(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(link_page(&st.records, &org).await?))
}

async fn written(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(w): Json<Written>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        super::write_down(&st.records, &org, &w, &d.who).await?,
    ))
}

async fn import(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Import>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(super::import(&st.records, &org, &i, &d.who).await?))
}

async fn sort(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(ai::sort(&st.records, &org, &d.email, &d.who).await?))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Words {
    pub text: String,
}

fn done(r: ApiResult<RecordView>) -> Answer {
    r.map(|r| Json(r.json()))
}

async fn save_draft(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(w): Json<Words>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    done(super::draft(&st.records, &org, &id, &w.text, "person", &d.who).await)
}

async fn suggest(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    done(ai::suggest(&st.records, &org, &id, &d.email, &d.who).await)
}

async fn reply(State(st): St, h: HeaderMap, Path((org, id)): One, Json(w): Json<Words>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    done(super::reply(&st.records, &org, &id, &w.text, &d.email).await)
}

async fn close(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    done(super::close(&st.records, &org, &id, &d.who).await)
}

async fn google_places(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("connect places to Google")?;
    Ok(Json(google::locations(&st.records, &org, &d.email).await?))
}

#[derive(Deserialize)]
struct Tie {
    /// As Google names it; empty to let go of it.
    location: String,
}

async fn connect(State(st): St, h: HeaderMap, Path((org, id)): One, Json(t): Json<Tie>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("connect places to Google")?;
    done(google::connect(&st.records, &org, &id, &t.location, &d.who).await)
}

async fn read(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let place = must(&st.records, &org, "places", &id).await?;
    let changed = google::read(&st.records, &org, &place, &d.who).await?;
    Ok(Json(json!({ "changed": changed })))
}

async fn hear(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(c): Json<Heard>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    done(complaints::hear(&st.records, &org, &c, &d.who).await)
}

async fn change(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(c): Json<Change>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    done(complaints::change(&st.records, &org, &id, &c, &d.who).await)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Review {
    /// Id of the review.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Reply {
    /// Id of the review.
    id: String,
    /// The answer, as it is shown to everybody.
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeOf {
    /// Id of the complaint.
    id: String,
    #[serde(rename = "with")]
    change: Change,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "customers_review_figures",
            "Reviews of the places by month, place, theme and feeling.",
            |c: ToolCall, a: Asked| async move { figures(&c.state.records, &c.org, &a).await },
        )
        .for_members(),
        McpTool::read(
            "customers_review_links",
            "Review links with where they lead and how often they were opened.",
            |c: ToolCall, _: Nothing| async move { link_page(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::write(
            "customers_write_review",
            "Write down a review from another site or from paper.",
            |c: ToolCall, w: Written| async move {
                super::write_down(&c.state.records, &c.org, &w, &c.actor).await
            },
        )
        .for_members(),
        McpTool::write(
            "customers_draft_review_reply",
            "Let the AI write a draft of an answer to a review. It is not sent.",
            |c: ToolCall, r: Review| async move {
                Ok::<Value, _>(
                    ai::suggest(&c.state.records, &c.org, &r.id, &c.actor.email, &c.actor)
                        .await?
                        .json(),
                )
            },
        )
        .for_members(),
        McpTool::write(
            "customers_reply_to_review",
            "Answer a review. On a Google review the answer is public at once.",
            |c: ToolCall, r: Reply| async move {
                Ok::<Value, _>(
                    super::reply(&c.state.records, &c.org, &r.id, &r.text, &c.actor.email)
                        .await?
                        .json(),
                )
            },
        )
        .for_members()
        .confirmed(),
        McpTool::write(
            "customers_change_complaint",
            "Change a complaint: its state, owner, due day, and what was done.",
            |c: ToolCall, a: ChangeOf| async move {
                Ok::<Value, _>(
                    complaints::change(&c.state.records, &c.org, &a.id, &a.change, &c.actor)
                        .await?
                        .json(),
                )
            },
        )
        .for_members(),
    ]
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}
