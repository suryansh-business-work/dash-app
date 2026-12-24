//! The routes of the assistant, under `/api/o/{org}/assistant`. [`Member`] routes work on what is the person's own;
//! a bare [`Desk`] is for owners and admins.

use super::chats::RateInput;
use super::context::{BlockInput, PreviewInput};
use super::feedback::ReviewInput;
use super::guard;
use super::handover::{AnswerInput, HandoverInput};
use super::knowledge::ArticleInput;
use super::people::PersonInput;
use super::settings::{ModelsInput, SettingsInput, StopInput};
use super::shown;
use super::turn::QuestionInput;
use crate::desk::{Desk, Member, days_of, pick};
use axum::extract::Query as Params;
use axum::http::StatusCode;
use axum::routing::{MethodRouter, delete, get, post, put};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

type Query = Params<HashMap<String, String>>;
type Answer = ApiResult<Json<Value>>;
type Made = ApiResult<(StatusCode, Json<Value>)>;

/// What the drawer in the other portals' headers uses. All of it is about the person's own questions.
pub const SHARED: &[&str] = &[
    "assistant/start",
    "assistant/questions",
    "assistant/chats",
    "assistant/actions",
];

pub fn router() -> Router<AppState> {
    let routes: [(&str, MethodRouter<AppState>); 43] = [
        ("start", get(start)),
        ("alerts", get(alerts)),
        ("alerts/{id}/dismiss", post(dismiss)),
        ("pages", get(pages)),
        ("help", post(help)),
        ("chats", get(chats).delete(forget_chats)),
        ("chats/{id}", get(chat).delete(delete_chat)),
        ("chats/{id}/rename", post(rename)),
        ("questions", post(ask)),
        ("questions/{id}/stop", post(stop_answer)),
        ("questions/{id}/rate", post(rate)),
        ("actions/{id}/decide", post(decide)),
        ("actions/{id}/undo", post(undo)),
        ("memory", get(memory).post(remember).delete(forget_all)),
        ("memory/{id}", delete(forget)),
        ("handovers", post(hand_over)),
        ("handovers/{id}/answer", post(answer_handover)),
        ("handovers/{id}/close", post(close_handover)),
        ("search", get(search)),
        ("read/{id}", get(read_article)),
        ("articles", get(articles).post(new_article)),
        (
            "articles/{id}",
            get(article).put(save_article).delete(delete_article),
        ),
        ("articles/{id}/restore", post(restore)),
        ("settings", get(settings).put(save_settings)),
        ("stop", post(stop)),
        ("models", get(models).put(save_models)),
        ("notes", get(notes).post(new_note)),
        ("notes/{id}", put(save_note).delete(delete_note)),
        ("preview", post(preview)),
        ("guard/test", post(test_guard)),
        ("tools", get(tools)),
        ("people", get(people)),
        ("people/{id}", put(save_person)),
        ("people/{id}/lift", post(lift)),
        ("report", get(report)),
        ("cost", get(cost)),
        ("log/questions", get(question_log)),
        ("log/chats", get(chat_log)),
        ("log/chats/{id}", get(chat_of_somebody)),
        ("audit", get(audit)),
        ("audit/verify", get(verify)),
        ("feedback", get(feedback)),
        ("feedback/{id}", post(review)),
    ];
    routes.into_iter().fold(Router::new(), |r, (path, to)| {
        r.route(&format!("/o/{{org}}/assistant/{path}"), to)
    })
}

fn made(v: Value) -> Made {
    Ok((StatusCode::CREATED, Json(v)))
}

/* ------------------------------- the person ------------------------------- */

async fn start(Member(d): Member) -> Answer {
    Ok(Json(d.assistant_start().await?))
}

async fn alerts(Member(d): Member) -> Answer {
    Ok(Json(d.alerts().await?))
}

async fn dismiss(Member(d): Member) -> Answer {
    Ok(Json(d.dismiss_alert(&d.id).await?))
}

async fn pages(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(d.find_pages(pick(&q, "q").unwrap_or_default()).await?))
}

#[derive(Deserialize)]
struct WhereInput {
    question: String,
}

async fn help(Member(d): Member, Json(input): Json<WhereInput>) -> Answer {
    Ok(Json(d.help(&input.question).await?))
}

async fn chats(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(d.chat_list(&q).await?))
}

async fn forget_chats(Member(d): Member) -> Answer {
    Ok(Json(d.delete_chats(None).await?))
}

async fn chat(Member(d): Member) -> Answer {
    let mut found = d.chat_detail(&d.id).await?;
    found["handovers"] = d.handovers_of(&d.id).await?.into();
    Ok(Json(found))
}

async fn delete_chat(Member(d): Member) -> Answer {
    Ok(Json(d.delete_chats(Some(&d.id)).await?))
}

#[derive(Deserialize)]
struct TitleInput {
    title: String,
}

async fn rename(Member(d): Member, Json(input): Json<TitleInput>) -> Answer {
    Ok(Json(d.rename_chat(&d.id, &input.title).await?))
}

async fn ask(Member(d): Member, Json(input): Json<QuestionInput>) -> Made {
    made(super::chats::message_view(&d.ask_assistant(&input).await?))
}

async fn stop_answer(Member(d): Member) -> Answer {
    Ok(Json(d.stop_answer(&d.id).await?))
}

async fn rate(Member(d): Member, Json(input): Json<RateInput>) -> Answer {
    Ok(Json(d.rate_answer(&d.id, &input).await?))
}

#[derive(Deserialize)]
struct YesInput {
    approve: bool,
}

async fn decide(Member(d): Member, Json(input): Json<YesInput>) -> Answer {
    Ok(Json(d.decide_action(&d.id, input.approve).await?))
}

async fn undo(Member(d): Member) -> Answer {
    Ok(Json(d.undo_action(&d.id).await?))
}

async fn memory(Member(d): Member) -> Answer {
    Ok(Json(d.memory_list().await?))
}

#[derive(Deserialize)]
struct FactInput {
    text: String,
}

async fn remember(Member(d): Member, Json(input): Json<FactInput>) -> Made {
    made(d.remember(&input.text, false).await?)
}

async fn forget_all(Member(d): Member) -> Answer {
    Ok(Json(d.forget(None).await?))
}

async fn forget(Member(d): Member) -> Answer {
    Ok(Json(d.forget(Some(&d.id)).await?))
}

async fn hand_over(Member(d): Member, Json(input): Json<HandoverInput>) -> Made {
    made(d.hand_over(&input).await?.json())
}

async fn close_handover(Member(d): Member) -> Answer {
    Ok(Json(d.close_handover().await?.json()))
}

async fn search(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(
        d.search_articles(pick(&q, "q").unwrap_or_default()).await?,
    ))
}

async fn read_article(Member(d): Member) -> Answer {
    let a = d.readable_article(&d.id).await?;
    Ok(Json(
        json!({ "id": a.id, "title": a.title, "topic": a.topic, "body": a.body, "updatedAt": crate::util::iso(a.updated_at) }),
    ))
}

/* -------------------------------- managers -------------------------------- */

async fn answer_handover(d: Desk, Json(input): Json<AnswerInput>) -> Answer {
    Ok(Json(d.answer_handover(&input).await?.json()))
}

async fn articles(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.article_list(&q).await?))
}

async fn new_article(d: Desk, Json(input): Json<ArticleInput>) -> Made {
    made(shown(&d.save_article(None, &input).await?))
}

async fn article(d: Desk) -> Answer {
    Ok(Json(d.article_detail(&d.id).await?))
}

async fn save_article(d: Desk, Json(input): Json<ArticleInput>) -> Answer {
    Ok(Json(shown(&d.save_article(Some(&d.id), &input).await?)))
}

async fn delete_article(d: Desk) -> Answer {
    Ok(Json(d.delete_article(&d.id).await?))
}

#[derive(Deserialize)]
struct RestoreInput {
    version: i64,
}

async fn restore(d: Desk, Json(input): Json<RestoreInput>) -> Answer {
    Ok(Json(shown(&d.restore_article(&d.id, input.version).await?)))
}

/// The settings with the rules they make.
async fn settings(d: Desk) -> Answer {
    let s = d.assistant().await?;
    Ok(Json(
        json!({ "settings": s, "rules": guard::rules(&s.guard) }),
    ))
}

async fn save_settings(d: Desk, Json(input): Json<SettingsInput>) -> Answer {
    let s = d.save_assistant(&input).await?;
    Ok(Json(
        json!({ "settings": s, "rules": guard::rules(&s.guard) }),
    ))
}

async fn stop(d: Desk, Json(input): Json<StopInput>) -> Answer {
    let s = d.stop_assistant(&input).await?;
    Ok(Json(
        json!({ "settings": s, "rules": guard::rules(&s.guard) }),
    ))
}

async fn models(d: Desk) -> Answer {
    Ok(Json(d.assistant_models().await?))
}

async fn save_models(d: Desk, Json(input): Json<ModelsInput>) -> Answer {
    Ok(Json(d.save_assistant_models(&input).await?))
}

async fn notes(d: Desk) -> Answer {
    Ok(Json(d.block_list().await?))
}

async fn new_note(d: Desk, Json(input): Json<BlockInput>) -> Made {
    made(d.save_block(None, &input).await?)
}

async fn save_note(d: Desk, Json(input): Json<BlockInput>) -> Answer {
    Ok(Json(d.save_block(Some(&d.id), &input).await?))
}

async fn delete_note(d: Desk) -> Answer {
    Ok(Json(d.delete_block(&d.id).await?))
}

async fn preview(d: Desk, Json(input): Json<PreviewInput>) -> Answer {
    Ok(Json(d.preview_told(&input).await?))
}

#[derive(Deserialize)]
struct TestInput {
    text: String,
    /// As an owner or admin would write it.
    #[serde(default)]
    manager: bool,
}

async fn test_guard(d: Desk, Json(input): Json<TestInput>) -> Answer {
    Ok(Json(d.test_guard(&input.text, input.manager).await?))
}

async fn tools(d: Desk) -> Answer {
    Ok(Json(d.tool_list().await?))
}

async fn people(d: Desk) -> Answer {
    Ok(Json(d.assistant_people().await?))
}

/// The `{id}` is the person's email.
async fn save_person(d: Desk, Json(input): Json<PersonInput>) -> Answer {
    Ok(Json(d.save_person(&d.id, &input).await?))
}

async fn lift(d: Desk) -> Answer {
    Ok(Json(d.lift_suspension(&d.id).await?))
}

async fn report(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.assistant_report(days_of(&q)).await?))
}

async fn cost(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.assistant_cost(days_of(&q)).await?))
}

async fn question_log(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.question_log(&q).await?))
}

async fn chat_log(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.chat_log(&q).await?))
}

async fn chat_of_somebody(d: Desk) -> Answer {
    Ok(Json(d.chat_of_somebody(&d.id).await?))
}

async fn audit(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.audit_list(&q).await?))
}

async fn verify(d: Desk) -> Answer {
    Ok(Json(d.verify_audit().await?))
}

async fn feedback(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.feedback_list(&q).await?))
}

async fn review(d: Desk, Json(input): Json<ReviewInput>) -> Answer {
    Ok(Json(d.review_feedback(&d.id, &input).await?))
}
