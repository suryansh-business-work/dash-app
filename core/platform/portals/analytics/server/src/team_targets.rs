//! What each person of the team is to reach in a month: one target a person and month, made of goals the organization
//! words and measures itself. Owners and admins set it; the person reports how far they came and may correct the report
//! until it is reviewed. A reviewed month is closed until somebody opens it again and says why. Members see only their
//! own.

use crate::audit;
use crate::kept::Kept;
use crate::metrics::Viewer;
use crate::period::{iso, round1};
use crate::planner;
use crate::store;
use crate::target_reminders::{self, Reminders};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::parse_month;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::tenancy;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const TARGETS: &str = "_team_targets";
const MAX_GOALS: usize = 20;
/// The most one list answers; a month of a large team is far below.
const SHOWN: i64 = 1000;
const QUEUE: usize = 5;
/// Steps of its history a target keeps.
const STEPS: usize = 50;
const MOST: f64 = 1e12;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Assigned,
    Submitted,
    Reviewed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Goal {
    /// Left out, it gets one; keep it when changing a goal.
    pub id: String,
    /// What is measured, in the organization's own words: "Deals won".
    pub title: String,
    pub description: String,
    /// The figure to reach; none for a goal without a number.
    pub target: Option<f64>,
    /// What the figure counts: "deals", "%", "hours".
    pub unit: String,
}

/// How far one goal came.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Outcome {
    /// The goal's id.
    pub goal: String,
    /// The figure reached, when the goal has one.
    pub reached: Option<f64>,
    /// What was achieved, in words.
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Report {
    pub percent: i64,
    pub outcomes: Vec<Outcome>,
    pub comment: String,
    pub at: String,
    /// Sent this often, corrections counted.
    pub times: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Review {
    /// What counts in the end; the person's own figure unless the reviewer changed it.
    pub percent: i64,
    pub comment: String,
    pub by: String,
    pub at: String,
}

/// One thing that happened to a target.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// assigned, changed, reported, reviewed or reopened.
    pub did: String,
    pub by: String,
    pub at: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Target {
    pub person: String,
    pub name: String,
    /// `YYYY-MM`.
    pub month: String,
    pub goals: Vec<Goal>,
    pub notes: String,
    pub status: Status,
    pub report: Option<Report>,
    pub review: Option<Review>,
    pub history: Vec<Step>,
    /// The day the person was last reminded.
    pub reminded: String,
}

pub type Saved = Kept<Target>;

impl Target {
    /// What counts as done: the review's figure, else the person's own.
    pub fn percent(&self) -> Option<i64> {
        let reviewed = self.review.as_ref().map(|r| r.percent);
        reviewed.or(self.report.as_ref().map(|r| r.percent))
    }

    fn step(&mut self, did: &str, by: &str, note: &str) {
        self.history.push(Step {
            did: did.into(),
            by: by.into(),
            at: iso(store::now()),
            note: note.into(),
        });
        let extra = self.history.len().saturating_sub(STEPS);
        self.history.drain(..extra);
    }
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let coll = store::coll(db, TARGETS);
    coll.create_index(store::index(
        doc! { "orgId": 1, "body.person": 1, "body.month": 1 },
        true,
    ))
    .await?;
    coll.create_index(store::index(doc! { "orgId": 1, "body.month": -1 }, false))
        .await
        .map(|_| ())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/team-targets", get(list).post(assign))
        .route("/o/{org}/analytics/team-targets/summary", get(summary))
        .route(
            "/o/{org}/analytics/team-targets/settings",
            get(settings).put(save_settings),
        )
        .route(
            "/o/{org}/analytics/team-targets/{id}",
            get(one).put(change).delete(remove),
        )
        .route("/o/{org}/analytics/team-targets/{id}/report", post(report))
        .route("/o/{org}/analytics/team-targets/{id}/review", post(review))
        .route("/o/{org}/analytics/team-targets/{id}/reopen", post(reopen))
}

// ---- Rules ----

struct Fields(FieldErrors);

impl Fields {
    fn text(&mut self, key: &str, v: &mut String, most: usize) {
        *v = v.trim().to_owned();
        if v.chars().count() > most {
            self.0
                .insert(key.into(), format!("Keep it under {most} characters."));
        }
    }

    fn figure(&mut self, key: &str, v: Option<f64>) {
        if v.is_some_and(|v| !(0.0..=MOST).contains(&v)) {
            self.0.insert(key.into(), "Use a number from 0 up.".into());
        }
    }

    fn percent(&mut self, v: i64) {
        if !(0..=100).contains(&v) {
            self.0.insert("percent".into(), "Use 0 to 100.".into());
        }
    }

    fn done(self) -> ApiResult<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ApiError::invalid(self.0))
        }
    }
}

fn is_month(m: &str) -> bool {
    parse_month(m).is_some_and(|(y, _)| (2000..=2100).contains(&y))
}

fn checked_goals(e: &mut Fields, goals: &mut [Goal], notes: &mut String) {
    if goals.is_empty() || goals.len() > MAX_GOALS {
        let why = format!("Give 1 to {MAX_GOALS} goals.");
        e.0.insert("goals".into(), why);
    }
    let mut seen: Vec<String> = Vec::new();
    for (i, g) in goals.iter_mut().enumerate().take(MAX_GOALS) {
        let at = |key: &str| format!("goals.{i}.{key}");
        e.text(&at("title"), &mut g.title, 120);
        if g.title.is_empty() {
            e.0.insert(at("title"), "Say what is to be reached.".into());
        }
        e.text(&at("description"), &mut g.description, 1000);
        e.text(&at("unit"), &mut g.unit, 40);
        e.figure(&at("target"), g.target);
        if g.id.is_empty() || g.id.len() > 40 || seen.contains(&g.id) {
            g.id = store::uuid_like()[..8].to_owned();
        }
        seen.push(g.id.clone());
    }
    e.text("notes", notes, 2000);
}

fn managers_only(v: &Viewer, what: &str) -> ApiResult<()> {
    if v.all {
        return Ok(());
    }
    Err(ApiError::forbidden(format!(
        "Only the organization's owners and admins can {what}."
    )))
}

/// The target, when the caller may see it. Somebody else's is not there for a member.
pub async fn find(records: &Records, org: &str, v: &Viewer, id: &str) -> ApiResult<Saved> {
    Saved::find(&records.db, TARGETS, org, id)
        .await?
        .filter(|t| v.all || t.body.person == v.email)
        .ok_or_else(|| ApiError::not_found("No such target."))
}

fn json_of(t: &Saved, v: &Viewer, due: &[String]) -> Value {
    let mut out = json!(t.body);
    let b = &t.body;
    let own = b.person == v.email;
    out["id"] = json!(t.id);
    out["version"] = json!(t.version);
    out["assignedBy"] = json!(t.owner);
    out["updatedAt"] = json!(iso(t.updated));
    out["percent"] = json!(b.percent());
    out["due"] = json!(b.status == Status::Assigned && due.contains(&b.month));
    out["mayChange"] = json!(v.all && b.status == Status::Assigned);
    out["mayReport"] = json!(own && b.status != Status::Reviewed);
    out["mayReview"] = json!(v.all && b.status == Status::Submitted);
    out["mayReopen"] = json!(v.all && b.status == Status::Reviewed);
    out["mayDelete"] = json!(v.all);
    out
}

// ---- Changing ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NewTarget {
    /// The email address of somebody who opens Analytics in this organization.
    pub person: String,
    /// The month, like 2026-11.
    pub month: String,
    /// 1 to 20.
    pub goals: Vec<Goal>,
    pub notes: String,
}

async fn tell(records: &Records, org: &str, by: &str, did: &str, t: &Saved) {
    let b = &t.body;
    let what = format!("team-targets.{did}");
    let values = json!({ "person": b.person, "month": b.month, "status": b.status, "goals": b.goals.len(), "percent": b.percent() });
    let title = format!("Target of {} for {}", b.name, b.month);
    audit::publish(records, org, by, &what, (&t.id, &title), values).await;
}

pub async fn assign_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    mut n: NewTarget,
) -> ApiResult<Saved> {
    managers_only(v, "set targets for people")?;
    let mut e = Fields(FieldErrors::new());
    let person = n.person.trim().to_lowercase();
    let staff = if person.is_empty() {
        None
    } else {
        records.staff().get(org, &person).await?
    };
    if staff.is_none() {
        let why = "Choose somebody who may open Analytics here.";
        e.0.insert("person".into(), why.into());
    }
    let month = n.month.trim().to_owned();
    if !is_month(&month) {
        e.0.insert("month".into(), "Choose a month, like 2026-11.".into());
    }
    checked_goals(&mut e, &mut n.goals, &mut n.notes);
    e.done()?;
    let mut target = Target {
        name: staff.map(|s| s.name).unwrap_or_default(),
        person,
        month,
        goals: n.goals,
        notes: n.notes,
        ..Target::default()
    };
    target.step("assigned", &v.email, "");
    let Some(saved) = Saved::add(&records.db, TARGETS, org, &v.email, target).await? else {
        let mut e = FieldErrors::new();
        let why = "This person already has a target for that month. Open it to change its goals.";
        e.insert("month".into(), why.into());
        return Err(ApiError::invalid(e));
    };
    tell(records, org, &v.email, "assigned", &saved).await;
    Ok(saved)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Change {
    /// The version that was read; refused when somebody changed it since.
    pub version: i64,
    pub goals: Vec<Goal>,
    pub notes: String,
}

/// Goals and notes, only while nobody reported on them: they are what was agreed.
pub async fn change_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    id: &str,
    mut c: Change,
) -> ApiResult<Saved> {
    managers_only(v, "change targets")?;
    let was = find(records, org, v, id).await?;
    if was.body.status != Status::Assigned {
        return Err(ApiError::bad_request(
            "Goals stay as they are once the person has reported on them.",
        ));
    }
    let mut e = Fields(FieldErrors::new());
    checked_goals(&mut e, &mut c.goals, &mut c.notes);
    e.done()?;
    let mut next = Target {
        goals: c.goals,
        notes: c.notes,
        ..was.body.clone()
    };
    next.step("changed", &v.email, "");
    keep(records, org, v, was, (c.version, "changed"), next).await
}

async fn keep(
    records: &Records,
    org: &str,
    v: &Viewer,
    was: Saved,
    (version, did): (i64, &str),
    next: Target,
) -> ApiResult<Saved> {
    let saved = was
        .replace(&records.db, TARGETS, org, (&v.email, version), next)
        .await?;
    tell(records, org, &v.email, did, &saved).await;
    Ok(saved)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ReportIn {
    /// The version that was read.
    pub version: i64,
    /// How much of it all is done, 0 to 100.
    pub percent: i64,
    /// How far each goal came.
    pub outcomes: Vec<Outcome>,
    pub comment: String,
}

/// The person's own report; until it is reviewed, sending it again replaces it.
pub async fn report_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    id: &str,
    mut r: ReportIn,
) -> ApiResult<Saved> {
    let was = find(records, org, v, id).await?;
    if was.body.person != v.email {
        return Err(ApiError::forbidden(
            "Only the person a target is for reports on it.",
        ));
    }
    if was.body.status == Status::Reviewed {
        return Err(ApiError::bad_request(
            "This month was reviewed and is closed. Ask an owner or admin to open it again.",
        ));
    }
    let mut e = Fields(FieldErrors::new());
    e.percent(r.percent);
    e.text("comment", &mut r.comment, 5000);
    let known = |id: &str| was.body.goals.iter().any(|g| g.id == id);
    r.outcomes.retain(|o| known(&o.goal));
    for (i, o) in r.outcomes.iter_mut().enumerate() {
        e.figure(&format!("outcomes.{i}.reached"), o.reached);
        e.text(&format!("outcomes.{i}.note"), &mut o.note, 2000);
    }
    let told = |o: &Outcome| o.reached.is_some() || !o.note.is_empty();
    if r.comment.is_empty() && !r.outcomes.iter().any(told) {
        let why = "Say what you achieved, on a goal or here.";
        e.0.entry("comment".into()).or_insert(why.into());
    }
    e.done()?;
    let mut next = Target {
        status: Status::Submitted,
        report: Some(Report {
            percent: r.percent,
            outcomes: r.outcomes,
            comment: r.comment,
            at: iso(store::now()),
            times: was.body.report.as_ref().map_or(0, |r| r.times) + 1,
        }),
        ..was.body.clone()
    };
    next.step("reported", &v.email, "");
    keep(records, org, v, was, (r.version, "reported"), next).await
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ReviewIn {
    /// The version that was read.
    pub version: i64,
    /// What counts, 0 to 100; the person's own figure when left out.
    pub percent: Option<i64>,
    pub comment: String,
}

pub async fn review_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    id: &str,
    mut r: ReviewIn,
) -> ApiResult<Saved> {
    managers_only(v, "review targets")?;
    let was = find(records, org, v, id).await?;
    if was.body.status != Status::Submitted {
        return Err(ApiError::bad_request(
            "Only a target with a report waiting can be reviewed.",
        ));
    }
    let percent = r.percent.or(was.body.percent()).unwrap_or_default();
    let mut e = Fields(FieldErrors::new());
    e.percent(percent);
    e.text("comment", &mut r.comment, 2000);
    e.done()?;
    let mut next = Target {
        status: Status::Reviewed,
        review: Some(Review {
            percent,
            comment: r.comment.clone(),
            by: v.email.clone(),
            at: iso(store::now()),
        }),
        ..was.body.clone()
    };
    next.step("reviewed", &v.email, &r.comment);
    keep(records, org, v, was, (r.version, "reviewed"), next).await
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Again {
    /// The version that was read.
    pub version: i64,
    /// Why it is opened again: the history keeps it, and the person reads it.
    pub reason: String,
}

/// Takes the review back, so that the person may correct the report.
pub async fn reopen_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    id: &str,
    mut a: Again,
) -> ApiResult<Saved> {
    managers_only(v, "open a reviewed target again")?;
    let was = find(records, org, v, id).await?;
    if was.body.status != Status::Reviewed {
        return Err(ApiError::bad_request("This target is not closed."));
    }
    let mut e = Fields(FieldErrors::new());
    e.text("reason", &mut a.reason, 500);
    if a.reason.chars().count() < 3 {
        e.0.insert("reason".into(), "Say why it is opened again.".into());
    }
    e.done()?;
    let mut next = Target {
        status: Status::Submitted,
        review: None,
        ..was.body.clone()
    };
    next.step("reopened", &v.email, &a.reason);
    keep(records, org, v, was, (a.version, "reopened"), next).await
}

pub async fn remove_of(records: &Records, org: &str, v: &Viewer, id: &str) -> ApiResult<Value> {
    managers_only(v, "delete targets")?;
    let was = find(records, org, v, id).await?;
    was.remove(&records.db, TARGETS, org).await?;
    tell(records, org, &v.email, "deleted", &was).await;
    Ok(json!({ "deleted": true }))
}

// ---- Reading ----

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Wanted {
    /// One month, like 2026-11; every month when left out.
    pub month: String,
    /// One person's email address.
    pub person: String,
    /// assigned, submitted or reviewed.
    pub status: String,
}

/// The targets the caller may see, the newest month first, and the goals used before to choose from.
pub async fn list_of(records: &Records, org: &str, v: &Viewer, w: Wanted) -> ApiResult<Value> {
    let mut f = Document::new();
    for (key, value) in [
        ("month", w.month),
        ("status", w.status),
        ("person", w.person.to_lowercase()),
    ] {
        if !value.trim().is_empty() {
            f.insert(format!("body.{key}"), value.trim());
        }
    }
    if !v.all {
        f.insert("body.person", &v.email);
    }
    let order = (doc! { "body.month": -1, "body.name": 1, "_id": 1 }, SHOWN);
    let rows = Saved::list(&records.db, TARGETS, org, f, order).await?;
    let due = target_reminders::due_months(&records.db, org, store::now()).await?;
    let mut used: Vec<Value> = Vec::new();
    if v.all {
        let last = (doc! { "createdAt": -1 }, 100);
        for t in Saved::list(&records.db, TARGETS, org, Document::new(), last).await? {
            for g in t.body.goals {
                let known = json!({ "title": g.title, "unit": g.unit });
                if used.len() < 50 && !used.contains(&known) {
                    used.push(known);
                }
            }
        }
    }
    let targets: Vec<Value> = rows.iter().map(|t| json_of(t, v, &due)).collect();
    Ok(json!({ "targets": targets, "usedGoals": used }))
}

/// Where the month stands: how many targets, who reported, what waits for a review, and the newest growth plan.
pub async fn summary_of(records: &Records, org: &str, v: &Viewer) -> ApiResult<Value> {
    let db = &records.db;
    let now = store::now();
    let month = target_reminders::today(db, org, now).await?[..7].to_owned();
    let due = target_reminders::due_months(db, org, now).await?;
    let mine =
        doc! { "body.person": &v.email, "body.status": "assigned", "body.month": { "$in": &due } };
    let oldest = || doc! { "body.report.at": 1, "_id": 1 };
    let owed = Saved::list(db, TARGETS, org, mine, (doc! { "body.month": 1 }, 12)).await?;
    let mut out = json!({
        "month": month,
        "owed": owed.iter().map(|t| json_of(t, v, &due)).collect::<Vec<_>>(),
        "team": Value::Null,
    });
    if !v.all {
        return Ok(out);
    }
    let this = doc! { "body.month": &month };
    let rows = Saved::list(db, TARGETS, org, this, (doc! { "_id": 1 }, SHOWN)).await?;
    let count = |s: Status| rows.iter().filter(|t| t.body.status == s).count();
    let percents: Vec<i64> = rows.iter().filter_map(|t| t.body.percent()).collect();
    let average = (!percents.is_empty())
        .then(|| round1(percents.iter().sum::<i64>() as f64 / percents.len() as f64));
    // Everybody a target can be set for.
    let people = tenancy::members(db, org)
        .await?
        .iter()
        .filter(|m| m.role != "member" || m.portals.iter().any(|p| *p == records.def.id))
        .count();
    let coll = store::coll(db, TARGETS);
    let waits = doc! { "orgId": org, "body.status": "submitted" };
    let late = doc! { "orgId": org, "body.status": "assigned", "body.month": { "$in": &due } };
    let queue = Saved::list(
        db,
        TARGETS,
        org,
        doc! { "body.status": "submitted" },
        (oldest(), QUEUE as i64),
    )
    .await?;
    out["team"] = json!({
        "people": people,
        "targets": rows.len(),
        "assigned": count(Status::Assigned),
        "submitted": count(Status::Submitted),
        "reviewed": count(Status::Reviewed),
        "averagePercent": average,
        "waiting": coll.count_documents(waits).await?,
        "reportsDue": coll.count_documents(late).await?,
        "queue": queue.iter().map(|t| json_of(t, v, &due)).collect::<Vec<_>>(),
        "plans": planner::summary(db, org).await?,
    });
    Ok(out)
}

// ---- Routes ----

async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    let (user, access) = state.org(headers, org).await?;
    Ok(Viewer::of(&user, &access))
}

/// A target as its page shows it, with what the caller may do.
pub async fn shown(records: &Records, org: &str, v: &Viewer, t: &Saved) -> ApiResult<Value> {
    let due = target_reminders::due_months(&records.db, org, store::now()).await?;
    Ok(json_of(t, v, &due))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(w): Query<Wanted>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(list_of(&state.records, &org, &v, w).await?))
}

async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(summary_of(&state.records, &org, &v).await?))
}

async fn assign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewTarget>,
) -> ApiResult<Response> {
    let v = viewer(&state, &headers, &org).await?;
    let t = assign_of(&state.records, &org, &v, n).await?;
    let link = crate::routes::portal_link(&state, &org);
    target_reminders::announce(&state.records, &org, &t.body, &link).await;
    Ok((
        StatusCode::CREATED,
        Json(shown(&state.records, &org, &v, &t).await?),
    )
        .into_response())
}

async fn one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    let t = find(&state.records, &org, &v, &id).await?;
    Ok(Json(shown(&state.records, &org, &v, &t).await?))
}

async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(remove_of(&state.records, &org, &v, &id).await?))
}

/// A route that changes one target with a body, as the function of that name does.
macro_rules! changing {
    ($route:ident, $body:ty, $does:ident) => {
        async fn $route(
            State(state): State<AppState>,
            headers: HeaderMap,
            Path((org, id)): Path<(String, String)>,
            Json(b): Json<$body>,
        ) -> ApiResult<Json<Value>> {
            let v = viewer(&state, &headers, &org).await?;
            let t = $does(&state.records, &org, &v, &id, b).await?;
            Ok(Json(shown(&state.records, &org, &v, &t).await?))
        }
    };
}
changing!(change, Change, change_of);
changing!(report, ReportIn, report_of);
changing!(review, ReviewIn, review_of);
changing!(reopen, Again, reopen_of);

async fn settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Reminders>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(target_reminders::load(&state.records.db, &org).await?))
}

async fn save_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(r): Json<Reminders>,
) -> ApiResult<Json<Reminders>> {
    let v = viewer(&state, &headers, &org).await?;
    Ok(Json(save_settings_of(&state.records, &org, &v, r).await?))
}

pub async fn save_settings_of(
    records: &Records,
    org: &str,
    v: &Viewer,
    r: Reminders,
) -> ApiResult<Reminders> {
    managers_only(v, "change the reminders")?;
    target_reminders::save(records, org, &v.email, r).await
}
