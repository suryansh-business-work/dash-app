//! Who has how much to do: open tasks, approvals to decide, comments and chats to answer and contacts to get back to,
//! counted for each person of the team and for nobody in particular.

use crate::common::{every, viewer};
use crate::social::chats::Chat;
use crate::store;
use crate::util::{day_key, now_ms, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Load {
    tasks: usize,
    /// Of the tasks, those that should be done already.
    overdue: usize,
    approvals: usize,
    comments: usize,
    chats: usize,
    follow_ups: usize,
}

impl Load {
    fn all(&self) -> usize {
        self.tasks + self.approvals + self.comments + self.chats + self.follow_ups
    }
}

#[derive(Default)]
struct Team(BTreeMap<String, Load>);

impl Team {
    /// What a person has; nobody in particular is the empty name.
    fn of(&mut self, who: Option<String>) -> &mut Load {
        let who = who.unwrap_or_default().trim().to_lowercase();
        self.0.entry(who).or_default()
    }
}

fn is(r: &RecordView, key: &str, what: &str) -> bool {
    text(&r.values, key).as_deref() == Some(what)
}

fn by(r: &RecordView, key: &str, today: &str) -> bool {
    text(&r.values, key).is_some_and(|d| d.as_str() <= today)
}

async fn workload(records: &Records, org: &str, tz: i64) -> ApiResult<Value> {
    let today = day_key(now_ms(), tz.clamp(-840, 840));
    let mut team = Team::default();
    for t in every(records, org, "tasks").await? {
        if is(&t, "status", "open") {
            let load = team.of(text(&t.values, "assignee"));
            load.tasks += 1;
            let late = by(&t, "dueDate", &today) && !is(&t, "dueDate", &today);
            load.overdue += usize::from(late);
        }
    }
    for a in every(records, org, "approvals").await? {
        if is(&a, "status", "pending") {
            team.of(text(&a.values, "reviewer")).approvals += 1;
        }
    }
    for c in every(records, org, "inbox").await? {
        if is(&c, "status", "open") {
            team.of(text(&c.values, "assignee")).comments += 1;
        }
    }
    for c in store::find::<Chat>(records, org, doc! { "data.status": "open" }).await? {
        team.of(c.data.assignee).chats += 1;
    }
    for c in every(records, org, "contacts").await? {
        if by(&c, "followUp", &today) {
            team.of(text(&c.values, "owner")).follow_ups += 1;
        }
    }
    let mut rows: Vec<(String, Load)> = team.0.into_iter().collect();
    // Nobody's work first: somebody has to take it.
    rows.sort_by_key(|(who, l)| (!who.is_empty(), Reverse(l.all())));
    let show = |(who, l): (String, Load)| {
        let mut v = json!(l);
        v["email"] = json!(who);
        v["all"] = json!(l.all());
        v
    };
    let people: Vec<Value> = rows.into_iter().map(show).collect();
    Ok(json!({ "people": people }))
}

#[derive(Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
struct Ask {
    /// Minutes ahead of UTC, for what today is; 330 when left out.
    tz: Option<i64>,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/workload", get(route))
}

async fn route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(a): Query<Ask>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    let tz = a.tz.unwrap_or(330);
    Ok(Json(workload(&st.records, &org, tz).await?))
}

pub fn tools() -> Vec<McpTool> {
    vec![McpTool::read(
        "get_team_workload",
        "How much each person of the team has to do: open and overdue tasks, approvals, comments, chats and follow-ups. An empty email is work nobody has yet.",
        |c: ToolCall, a: Ask| async move {
            workload(&c.state.records, &c.org, a.tz.unwrap_or(330)).await
        },
    )]
}
