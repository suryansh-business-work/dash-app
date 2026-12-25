//! The Note Taker API (under /api, behind the engine's write guard). Every member may book and read their own
//! meetings; what each person sees and may change is decided in [`super::access`], and the settings are for owners and
//! admins.

use super::actions::{ScheduleInput, TranscriptInput};
use super::deliveries::ChangeInput;
use super::notes::Notes;
use super::speakers::RenameInput;
use crate::desk::{Desk, Member, pick};
use axum::extract::Query as Params;
use axum::http::StatusCode;
use axum::routing::{MethodRouter, delete, get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde_json::{Map, Value};
use std::collections::HashMap;

type Query = Params<HashMap<String, String>>;
type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    let routes: [(&str, MethodRouter<AppState>); 18] = [
        ("meetings", get(list).post(schedule)),
        ("meetings/{id}", get(detail).merge(delete(remove))),
        ("meetings/{id}/join", post(join)),
        ("meetings/{id}/stop", post(stop)),
        ("meetings/{id}/cancel", post(cancel)),
        ("meetings/{id}/retry", post(retry)),
        ("meetings/{id}/regenerate", post(regenerate)),
        ("meetings/{id}/review", post(review)),
        ("meetings/{id}/notes", get(notes).put(put_notes)),
        (
            "meetings/{id}/transcript",
            get(transcript)
                .post(add_transcript)
                .merge(delete(remove_transcript)),
        ),
        ("meetings/{id}/activity", get(activity)),
        ("meetings/{id}/export", get(export)),
        ("meetings/{id}/sharing", get(sharing).put(share)),
        ("meetings/{id}/speakers", get(speakers).put(rename_speaker)),
        (
            "meetings/{id}/deliveries",
            get(deliveries).post(change_delivery),
        ),
        ("settings", get(settings).put(save_settings)),
        ("calendars", get(calendars).post(read_calendars)),
        ("options", get(options)),
    ];
    routes.into_iter().fold(Router::new(), |r, (path, to)| {
        r.route(&format!("/o/{{org}}/notetaker/{path}"), to)
    })
}

async fn list(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(d.list_meetings(&q).await?))
}

async fn schedule(
    Member(d): Member,
    Json(input): Json<ScheduleInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((StatusCode::CREATED, Json(d.schedule_meeting(&input).await?)))
}

async fn detail(Member(d): Member) -> Answer {
    Ok(Json(d.meeting_detail().await?))
}

async fn remove(Member(d): Member) -> Answer {
    Ok(Json(d.delete_meeting().await?))
}

async fn join(Member(d): Member) -> Answer {
    Ok(Json(d.join_now().await?))
}

async fn stop(Member(d): Member) -> Answer {
    Ok(Json(d.stop_meeting().await?))
}

async fn cancel(Member(d): Member) -> Answer {
    Ok(Json(d.cancel_meeting().await?))
}

async fn retry(Member(d): Member) -> Answer {
    Ok(Json(d.retry_meeting().await?))
}

async fn regenerate(Member(d): Member) -> Answer {
    Ok(Json(d.regenerate_notes().await?))
}

async fn review(Member(d): Member) -> Answer {
    Ok(Json(d.review_notes().await?))
}

async fn notes(Member(d): Member) -> Answer {
    Ok(Json(d.read_notes_of().await?))
}

async fn put_notes(Member(d): Member, Json(notes): Json<Notes>) -> Answer {
    Ok(Json(d.put_notes(&notes).await?))
}

async fn transcript(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(d.read_transcript(&q).await?))
}

async fn add_transcript(Member(d): Member, Json(input): Json<TranscriptInput>) -> Answer {
    Ok(Json(d.add_transcript(&input).await?))
}

async fn remove_transcript(Member(d): Member) -> Answer {
    Ok(Json(d.remove_transcript().await?))
}

async fn activity(Member(d): Member) -> Answer {
    Ok(Json(d.read_activity().await?))
}

async fn export(Member(d): Member, Params(q): Query) -> Answer {
    let with = matches!(pick(&q, "transcript"), Some("1" | "true"));
    Ok(Json(d.export_meeting(pick(&q, "format"), with).await?))
}

async fn calendars(Member(d): Member) -> Answer {
    Ok(Json(d.calendars().await?))
}

async fn read_calendars(Member(d): Member) -> Answer {
    Ok(Json(d.read_calendars().await?))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ShareInput {
    emails: Vec<String>,
}

async fn sharing(Member(d): Member) -> Answer {
    Ok(Json(d.read_sharing().await?))
}

async fn share(Member(d): Member, Json(input): Json<ShareInput>) -> Answer {
    Ok(Json(d.share_meeting(&input.emails).await?))
}

async fn speakers(Member(d): Member) -> Answer {
    Ok(Json(d.read_speakers().await?))
}

async fn rename_speaker(Member(d): Member, Json(input): Json<RenameInput>) -> Answer {
    Ok(Json(d.rename_speaker(&input).await?))
}

async fn deliveries(Member(d): Member) -> Answer {
    Ok(Json(d.read_deliveries().await?))
}

async fn change_delivery(Member(d): Member, Json(input): Json<ChangeInput>) -> Answer {
    Ok(Json(d.change_delivery(&input).await?))
}

async fn settings(Member(d): Member) -> Answer {
    Ok(Json(d.notetaker_settings().await?))
}

async fn save_settings(d: Desk, Json(input): Json<Map<String, Value>>) -> Answer {
    Ok(Json(d.save_notetaker_settings(&input).await?))
}

/// What the schedule form offers: the kinds of meeting and languages of this organization, and whether a bot can join.
async fn options(Member(d): Member) -> Answer {
    Ok(Json(d.notetaker_options().await?))
}
