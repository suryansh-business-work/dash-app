//! The routes of everything with the social networks behind it. Members work with comments, chats and mentions;
//! owners and admins set what goes out by itself.

use super::automation::{self, Automation};
use super::chats::{self, Ask, Change, Send};
use super::comments::Batch;
use super::people::{self, Person};
use super::queue::{self, Action};
use super::replies::{self, Saved};
use super::review::{self, Period};
use super::rules::{self, Rule};
use super::{accounts, comments, mentions, triage};
use crate::common::{Viewer, conflict, manager, viewer};
use crate::store;
use crate::util::now_ms;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{
    Json, Router,
    routing::{delete, get, post},
};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

type Res = ApiResult<Json<Value>>;
type At = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(super::followers::router())
        .route("/o/{org}/social/accounts", get(accounts_route))
        .route("/o/{org}/social/totals", get(totals_route))
        .route("/o/{org}/social/accounts/{id}/sync", post(sync_route))
        .route(
            "/o/{org}/social/accounts/{id}/pages",
            get(pages_route).post(choose_route),
        )
        .route("/o/{org}/social/accounts/{id}/posts", get(posts_route))
        .route(
            "/o/{org}/social/accounts/{id}/posts/{post}/insights",
            get(insights_route),
        )
        .route("/o/{org}/planner/posts/{id}/insights", get(record_route))
        .route(
            "/o/{org}/social/automation",
            get(automation_route).put(save_automation_route),
        )
        .route(
            "/o/{org}/social/rules",
            get(rules_route).post(save_rule_route),
        )
        .route("/o/{org}/social/rules/{id}", delete(remove_rule_route))
        .route("/o/{org}/social/actions", get(actions_route))
        .route("/o/{org}/social/actions/{id}/decide", post(decide_route))
        .route(
            "/o/{org}/social/replies",
            get(replies_route).post(save_reply_route),
        )
        .route("/o/{org}/social/replies/{id}", delete(remove_reply_route))
        .route("/o/{org}/inbox/read", post(read_route))
        .route("/o/{org}/inbox/bulk", post(batch_route))
        .route("/o/{org}/inbox/{id}/social", get(comment_route))
        .route("/o/{org}/inbox/{id}/reply", post(reply_route))
        .route("/o/{org}/inbox/{id}/moderate", post(moderate_route))
        .route("/o/{org}/chats", get(chats_route))
        .route("/o/{org}/chats/overview", get(overview_route))
        .route("/o/{org}/chats/read-all", post(read_all_route))
        .route(
            "/o/{org}/chats/reviews",
            get(reviews_route).post(review_route),
        )
        .route("/o/{org}/chats/reviews/{id}", delete(remove_review_route))
        .route(
            "/o/{org}/chats/messages.csv",
            get(async |s, h, p, q| file_route("csv", s, h, p, q).await),
        )
        .route(
            "/o/{org}/chats/messages.txt",
            get(async |s, h, p, q| file_route("txt", s, h, p, q).await),
        )
        .route(
            "/o/{org}/chats/messages.json",
            get(async |s, h, p, q| file_route("json", s, h, p, q).await),
        )
        .route("/o/{org}/chats/{id}", get(thread_route).post(update_route))
        .route("/o/{org}/chats/{id}/details", get(details_route))
        .route("/o/{org}/chats/{id}/judge", post(judge_route))
        .route("/o/{org}/chats/{id}/contact", post(contact_route))
        .route("/o/{org}/chats/{id}/send", post(send_route))
        .route("/o/{org}/chats/{id}/draft", post(draft_route))
        .route("/o/{org}/mentions", get(mentions_route))
        .route("/o/{org}/mentions/{id}", post(mark_route))
        .route("/o/{org}/hashtags", get(tags_route).post(look_route))
}

// ---- Accounts ----

async fn accounts_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let list = accounts::list(&st.records, &org).await?;
    Ok(Json(json!({ "accounts": list, "canManage": who.manager })))
}

/// Asks Integrations to read an account now instead of at its next turn.
pub async fn sync(
    records: &Records,
    org: &str,
    connection: &str,
    who: &Viewer,
) -> ApiResult<Value> {
    let a = accounts::of(records, org, connection).await?.data;
    let recent = doc! { "data.kind": "sync", "data.connection": connection, "at": { "$gt": now_ms() - 60_000 } };
    if store::count::<Action>(records, org, recent).await? > 0 {
        return Err(conflict(
            "This account is being read. Look again in a minute.",
        ));
    }
    let a = Action {
        kind: "sync".into(),
        connection: a.connection,
        network: a.network,
        ..Action::default()
    };
    queue::go(records, org, a, &who.email).await?;
    Ok(json!({ "asked": true }))
}

async fn sync_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(sync(&st.records, &org, &id, &who).await?))
}

async fn pages_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let who = manager(&st, &h, &org).await?;
    let pages = accounts::pages(&st.records, &org, &id, &who.email).await?;
    Ok(Json(pages))
}

#[derive(Deserialize)]
struct Chosen {
    page: String,
}

async fn choose_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Chosen>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    let done = accounts::choose(&st.records, &org, &id, &i.page, &who.email).await?;
    Ok(Json(done))
}

async fn posts_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(accounts::newest(&st.records, &org, &id).await?))
}

async fn insights_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, post)): Path<(String, String, String)>,
) -> Res {
    let by = viewer(&st, &h, &org).await?.email;
    let told = accounts::insights(&st.records, &org, &id, &post, &by).await?;
    Ok(Json(told))
}

async fn record_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let by = viewer(&st, &h, &org).await?.email;
    let told = accounts::insights_of(&st.records, &org, &id, &by).await?;
    Ok(Json(told))
}

// ---- What goes out by itself ----

async fn automation_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(automation::view(&st.records, &org, &who).await?))
}

async fn save_automation_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Automation>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    automation::store(&st.records, &org, i, &who.email).await?;
    Ok(Json(automation::view(&st.records, &org, &who).await?))
}

#[derive(Deserialize)]
struct Keep<T> {
    id: Option<String>,
    rev: Option<i64>,
    data: T,
}

async fn totals_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(accounts::totals(&st.records, &org).await?))
}

async fn rules_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(rules::list(&st.records, &org).await?))
}

async fn save_rule_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Keep<Rule>>,
) -> Res {
    let by = manager(&st, &h, &org).await?.email;
    let kept = rules::store(&st.records, &org, i.id.as_deref(), i.rev, i.data, &by);
    Ok(Json(kept.await?))
}

async fn remove_rule_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(rules::remove(&st.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct StateQuery {
    #[serde(default)]
    state: String,
}

async fn actions_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<StateQuery>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(queue::list(&st.records, &org, &q.state).await?))
}

#[derive(Deserialize)]
struct Decision {
    yes: bool,
    text: Option<String>,
}

async fn decide_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Decision>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let done = queue::decide(&st.records, &org, &id, i.yes, i.text.as_deref(), &who);
    Ok(Json(done.await?))
}

async fn replies_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(replies::list(&st.records, &org).await?))
}

async fn save_reply_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Keep<Saved>>,
) -> Res {
    let by = viewer(&st, &h, &org).await?.email;
    let kept = replies::store(&st.records, &org, i.id.as_deref(), i.rev, i.data, &by);
    Ok(Json(kept.await?))
}

async fn remove_reply_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(replies::remove(&st.records, &org, &id).await?))
}

// ---- Comments ----

#[derive(Deserialize)]
struct Read {
    #[serde(default)]
    ids: Vec<String>,
}

async fn read_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Read>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let read = triage::by_hand(&st.records, &org, &i.ids, &who.email);
    Ok(Json(read.await?))
}

async fn batch_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Batch>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let done = comments::batch(&st.records, &org, &i, &who.email);
    Ok(Json(done.await?))
}

async fn comment_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(comments::detail(&st.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct Reply {
    text: String,
    /// To the person alone, as a direct message.
    #[serde(default)]
    private: bool,
}

async fn reply_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Reply>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let item = comments::reply(&st.records, &org, &id, &i.text, i.private, &who).await?;
    Ok(Json(json!({ "item": item.json() })))
}

#[derive(Deserialize)]
struct Moderate {
    action: String,
}

async fn moderate_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Moderate>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let item = comments::moderate(&st.records, &org, &id, &i.action, &who).await?;
    Ok(Json(json!({ "item": item.json() })))
}

// ---- Chats ----

async fn chats_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Ask>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(chats::list(&st.records, &org, &q, &who.email).await?))
}

async fn overview_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(chats::overview(&st.records, &org, &who.email).await?))
}

#[derive(Deserialize)]
struct ReadAll {
    #[serde(default)]
    account: String,
}

async fn read_all_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<ReadAll>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(chats::read_all(&st.records, &org, &i.account).await?))
}

#[derive(Deserialize)]
struct Before {
    before: Option<i64>,
}

async fn thread_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Query(q): Query<Before>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(chats::thread(&st.records, &org, &id, q.before).await?))
}

async fn update_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Change>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(chats::update(&st.records, &org, &id, &i).await?))
}

async fn send_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Send>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let origin = st.cfg.public_origin.trim_end_matches('/');
    let sent = chats::send(&st.records, &org, origin, &id, &i, &who);
    Ok(Json(sent.await?))
}

async fn details_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(people::details(&st.records, &org, &id).await?))
}

async fn judge_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let judged = people::judge(&st.records, &org, &id, &who.email);
    Ok(Json(judged.await?))
}

async fn contact_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Person>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let kept = people::keep(&st.records, &org, &id, &i, &who.email);
    Ok(Json(kept.await?))
}

async fn reviews_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(review::list(&st.records, &org).await?))
}

async fn review_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Period>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let written = review::write(&st.records, &org, &i, &who.email);
    Ok(Json(written.await?))
}

async fn remove_review_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(review::remove(&st.records, &org, &id).await?))
}

async fn file_route(
    kind: &'static str,
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Period>,
) -> ApiResult<Response> {
    viewer(&st, &h, &org).await?;
    let bytes = review::file(&st.records, &org, &q, kind).await?;
    let name = review::file_name(kind);
    let mime = match kind {
        "txt" => "text/plain; charset=utf-8",
        "json" => "application/json",
        _ => "text/csv; charset=utf-8",
    };
    Ok(portal_engine::files::made(&name, mime, bytes))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Hint {
    hint: String,
    language: String,
}

async fn draft_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Hint>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let drafts = chats::draft(&st.records, &org, &id, &i.hint, &i.language, &who.email);
    Ok(Json(drafts.await?))
}

// ---- Mentions ----

#[derive(Deserialize)]
struct MentionsQuery {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    all: bool,
    page: Option<i64>,
}

async fn mentions_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<MentionsQuery>,
) -> Res {
    viewer(&st, &h, &org).await?;
    let page = q.page.unwrap_or(1);
    let found = mentions::list(&st.records, &org, &q.kind, q.all, page);
    Ok(Json(found.await?))
}

#[derive(Deserialize)]
struct Mark {
    done: bool,
}

async fn mark_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Mark>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(mentions::mark(&st.records, &org, &id, i.done).await?))
}

async fn tags_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(mentions::tags(&st.records, &org).await?))
}

#[derive(Deserialize)]
struct Look {
    tag: String,
    #[serde(default)]
    account: String,
}

async fn look_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Look>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let row = mentions::look(&st.records, &org, &i.tag, &i.account, &who);
    Ok(Json(row.await?))
}
