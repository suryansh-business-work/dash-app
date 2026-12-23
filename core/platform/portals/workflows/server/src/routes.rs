//! The Workflows API (under /api). Every route checks the person and their organization first; the functions behind
//! them check what that person may do.

use crate::drawing::Drawing;
use crate::flows::{self, Details, Who};
use crate::insights::{self, RunQuery};
use crate::schedules::{self, Wanted};
use crate::store::Settings;
use crate::templates::{self, TEMPLATES};
use crate::{approvals, builder, cron, improve, runs, settings, trust};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/flows", get(list).post(create))
        .route("/o/{org}/flows/{id}", get(one).put(save).delete(remove))
        .route("/o/{org}/flows/{id}/drawing", put(save_drawing))
        .route("/o/{org}/flows/{id}/revisions", get(revisions))
        .route("/o/{org}/flows/{id}/revisions/{number}", get(revision))
        .route("/o/{org}/flows/{id}/restore", post(restore))
        .route("/o/{org}/flows/{id}/live", post(go_live).delete(take_down))
        .route("/o/{org}/flows/{id}/run", post(run))
        .route("/o/{org}/flows/{id}/figures", get(figures))
        .route("/o/{org}/flows/{id}/trust", get(trusted).put(trust_step))
        .route("/o/{org}/flows/{id}/ideas", get(ideas).post(ask_ideas))
        .route(
            "/o/{org}/flows/{id}/ideas/{idea}",
            post(use_idea).delete(drop_idea),
        )
        .route("/o/{org}/flow-catalog", get(catalog))
        .route("/o/{org}/flow-templates", get(all_templates))
        .route("/o/{org}/flow-drafts", post(draw))
        .route("/o/{org}/flow-dashboard", get(dashboard))
        .route("/o/{org}/flow-runs", get(all_runs))
        .route("/o/{org}/flow-runs/{id}", get(one_run))
        .route("/o/{org}/flow-runs/{id}/{action}", post(act))
        .route("/o/{org}/flow-approvals", get(all_approvals))
        .route("/o/{org}/flow-approvals/{id}", post(decide))
        .route("/o/{org}/flow-decisions/{id}", post(review))
        .route(
            "/o/{org}/flow-schedules",
            get(all_schedules).post(new_schedule),
        )
        .route("/o/{org}/flow-schedules/preview", get(preview))
        .route(
            "/o/{org}/flow-schedules/{id}",
            put(save_schedule).delete(remove_schedule),
        )
        .route(
            "/o/{org}/flow-settings",
            get(read_settings).put(save_settings),
        )
        .route("/o/{org}/flow-settings/{action}", post(pause_everything))
}

async fn list(State(s): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(flows::list(&s.records, &org, &who).await?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct New {
    #[serde(flatten)]
    details: Details,
    /// One of these; none of them is a blank workflow.
    template: String,
    copy_of: String,
    drawing: Option<Drawing>,
}

/// Fills in what was left empty.
fn or(own: &mut String, other: &str) {
    if own.trim().is_empty() {
        other.clone_into(own);
    }
}

async fn create(
    State(s): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(new): Json<New>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    let mut d = new.details;
    let (drawing, made_with) = if !new.template.is_empty() {
        let t = templates::find(&new.template)
            .ok_or_else(|| ApiError::not_found("This template does not exist."))?;
        or(&mut d.name, &t.name);
        or(&mut d.description, &t.description);
        or(&mut d.goal, &t.goal);
        or(&mut d.category, &t.category);
        (t.drawing.clone(), "template")
    } else if !new.copy_of.is_empty() {
        let w = flows::find(&s.records, &org, &new.copy_of).await?;
        or(&mut d.name, &format!("{} (copy)", flows::field(&w, "name")));
        or(&mut d.description, &flows::field(&w, "description"));
        or(&mut d.goal, &flows::field(&w, "goal"));
        or(&mut d.category, &flows::field(&w, "category"));
        (
            flows::latest(&s.records, &org, &w.id).await?.drawing,
            "copy",
        )
    } else if let Some(drawing) = new.drawing {
        (drawing, "ai")
    } else {
        (Drawing::blank(), "blank")
    };
    let w = flows::create(&s.records, &org, &who, d, drawing, made_with).await?;
    Ok(Json(flows::get(&s.records, &org, &who, &w.id).await?))
}

async fn catalog(State(s): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    s.org(&h, &org).await?;
    Ok(Json(insights::catalog(&s.records, &org).await?))
}

async fn all_templates(State(s): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    s.org(&h, &org).await?;
    Ok(Json(json!({ "items": &*TEMPLATES })))
}

#[derive(Deserialize)]
struct Draw {
    request: String,
    /// The drawing to change; a new one without it.
    #[serde(default)]
    drawing: Option<Drawing>,
}

async fn draw(
    State(s): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(d): Json<Draw>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    let current = d.drawing.as_ref();
    Ok(Json(
        builder::build(&s.records, &org, &who.email, &d.request, current).await?,
    ))
}

async fn one(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(flows::get(&s.records, &org, &who, &id).await?))
}

async fn save(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(d): Json<Details>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        flows::save_details(&s.records, &org, &who, &id, &d).await?,
    ))
}

async fn remove(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(flows::remove(&s.records, &org, &who, &id).await?))
}

#[derive(Deserialize)]
struct Saved {
    /// The version it was drawn from.
    base: i64,
    drawing: Drawing,
    #[serde(default)]
    note: String,
}

async fn save_drawing(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(d): Json<Saved>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        flows::save_drawing(&s.records, &org, &who, &id, d.base, d.drawing, &d.note).await?,
    ))
}

async fn revisions(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    s.org(&h, &org).await?;
    Ok(Json(flows::revisions(&s.records, &org, &id).await?))
}

async fn revision(
    State(s): State<AppState>,
    Path((org, id, number)): Path<(String, String, i64)>,
    h: HeaderMap,
) -> Answer {
    s.org(&h, &org).await?;
    let r = flows::revision(&s.records, &org, &id, number).await?;
    Ok(Json(
        json!({ "number": r.number, "drawing": r.drawing, "note": r.note, "by": r.by }),
    ))
}

#[derive(Deserialize)]
struct Number {
    number: i64,
}

async fn restore(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(n): Json<Number>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        flows::restore(&s.records, &org, &who, &id, n.number).await?,
    ))
}

async fn go_live(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(flows::go_live(&s.records, &org, &who, &id).await?))
}

async fn take_down(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(flows::take_down(&s.records, &org, &who, &id).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Started {
    inputs: Value,
    test: bool,
}

async fn run(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(r): Json<Started>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    let run = flows::run(&s.records, &org, &who, &id, &r.inputs, r.test).await?;
    Ok(Json(run.line()))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Span {
    days: Option<i64>,
    /// The viewer's offset from UTC in minutes.
    offset: i32,
}

async fn figures(
    State(s): State<AppState>,
    Path((org, id)): One,
    Query(q): Query<Span>,
    h: HeaderMap,
) -> Answer {
    s.org(&h, &org).await?;
    let days = q.days.unwrap_or(30);
    Ok(Json(insights::figures(&s.records, &org, &id, days).await?))
}

async fn trusted(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(trust::list(&s.records, &org, &who, &id).await?))
}

async fn trust_step(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(w): Json<trust::Wanted>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(trust::set(&s.records, &org, &who, &id, &w).await?))
}

async fn ideas(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    s.org(&h, &org).await?;
    Ok(Json(improve::list(&s.records, &org, &id).await?))
}

async fn ask_ideas(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(improve::ask(&s.records, &org, &who, &id).await?))
}

async fn use_idea(
    State(s): State<AppState>,
    Path((org, id, idea)): Path<(String, String, String)>,
    h: HeaderMap,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        improve::apply(&s.records, &org, &who, &id, &idea).await?,
    ))
}

async fn drop_idea(
    State(s): State<AppState>,
    Path((org, id, idea)): Path<(String, String, String)>,
    h: HeaderMap,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        improve::dismiss(&s.records, &org, &who, &id, &idea).await?,
    ))
}

async fn dashboard(
    State(s): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Span>,
    h: HeaderMap,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    let days = q.days.unwrap_or(30);
    Ok(Json(
        insights::dashboard(&s.records, &org, &who, days, q.offset).await?,
    ))
}

async fn all_runs(
    State(s): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<RunQuery>,
    h: HeaderMap,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(insights::runs(&s.records, &org, &who, &q).await?))
}

async fn one_run(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    let run = insights::visible(&s.records, &org, &who, &id).await?;
    let mut out = runs::detail(&s.records, &run, &who).await?;
    let may = insights::controllable(&s.records, &org, &who, &id).await;
    out["mayControl"] = json!(may.is_ok());
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Rating {
    stars: i32,
    comment: String,
    /// For an undo: delete the records the run created too.
    delete_created: bool,
}

async fn act(
    State(s): State<AppState>,
    Path((org, id, action)): Path<(String, String, String)>,
    h: HeaderMap,
    body: Option<Json<Rating>>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    let r = &s.records;
    let b = body.map(|Json(b)| b).unwrap_or_default();
    if action == "rate" {
        insights::visible(r, &org, &who, &id).await?;
        return Ok(Json(
            runs::rate(r, &org, &id, b.stars, &b.comment, &who.email).await?,
        ));
    }
    insights::controllable(r, &org, &who, &id).await?;
    let done = match action.as_str() {
        "pause" => runs::pause(r, &org, &id).await?,
        "resume" => runs::resume(r, &org, &id).await?,
        "stop" => runs::stop(r, &org, &id, &who.email).await?,
        "retry" => runs::retry(r, &org, &id).await?,
        "rerun" => runs::rerun(r, &org, &id, &who.email, who.platform)
            .await?
            .line(),
        "undo" => runs::undo(r, &org, &id, &who.email, who.platform, b.delete_created)
            .await?
            .line(),
        _ => return Err(ApiError::not_found("There is no such action.")),
    };
    Ok(Json(done))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Which {
    status: String,
}

async fn all_approvals(
    State(s): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Which>,
    h: HeaderMap,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        approvals::list(&s.records, &org, &who, &q.status).await?,
    ))
}

#[derive(Deserialize)]
struct Choice {
    choice: String,
    #[serde(default)]
    comment: String,
}

async fn decide(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(c): Json<Choice>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        approvals::decide(&s.records, &org, &who, &id, &c.choice, &c.comment).await?,
    ))
}

async fn review(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(v): Json<approvals::Verdict>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(
        approvals::review(&s.records, &org, &who, &id, &v).await?,
    ))
}

async fn all_schedules(State(s): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    let mut out = schedules::list(&s.records, &org).await?;
    out["mayManage"] = json!(who.manager);
    Ok(Json(out))
}

async fn new_schedule(
    State(s): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(w): Json<Wanted>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    who.managers_only("schedule a workflow")?;
    Ok(Json(
        schedules::save(&s.records, &org, None, w, &who.email).await?,
    ))
}

async fn save_schedule(
    State(s): State<AppState>,
    Path((org, id)): One,
    h: HeaderMap,
    Json(w): Json<Wanted>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    who.managers_only("schedule a workflow")?;
    Ok(Json(
        schedules::save(&s.records, &org, Some(&id), w, &who.email).await?,
    ))
}

async fn remove_schedule(State(s): State<AppState>, Path((org, id)): One, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    who.managers_only("schedule a workflow")?;
    Ok(Json(schedules::remove(&s.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct When {
    cron: String,
    zone: String,
}

async fn preview(
    State(s): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<When>,
    h: HeaderMap,
) -> Answer {
    s.org(&h, &org).await?;
    cron::parse(&q.cron).map_err(ApiError::bad_request)?;
    Ok(Json(
        schedules::preview(&s.records, &org, &q.cron, &q.zone).await?,
    ))
}

async fn read_settings(State(s): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(settings::get(&s.records, &org, &who).await?))
}

async fn save_settings(
    State(s): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(next): Json<Settings>,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    Ok(Json(settings::save(&s.records, &org, &who, next).await?))
}

async fn pause_everything(
    State(s): State<AppState>,
    Path((org, action)): One,
    h: HeaderMap,
) -> Answer {
    let who = Who::of(&s, &h, &org).await?;
    who.managers_only("pause or resume everything")?;
    let runs = match action.as_str() {
        "pause-all" => runs::pause_all(&s.records, &org, &who.email).await?,
        "resume-all" => runs::resume_all(&s.records, &org).await?,
        _ => return Err(ApiError::not_found("There is no such action.")),
    };
    Ok(Json(
        json!({ "paused": action == "pause-all", "runs": runs }),
    ))
}
