//! What broke in a phone app: an app tells at its next start what ended it or which screen did not open, and this
//! portal passes it on to the Logs portal with DashApp's own errors (`mobile.screen-errors.created`,
//! `portal_engine::screen_errors`), where the platform's owner sees it.
//!
//! The app leaves out what a person typed; here everything that is not the kind of an error, a place in the code or a
//! few plain words goes too, whatever was sent. Anybody can call this address, so little is taken and not often.

use crate::kit::{Get, find, missing};
use crate::version;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::Document;
use portal_engine::customer::{fingerprint, open};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::Records;
use portal_engine::screen_errors::plain;
use serde::Deserialize;
use serde_json::{Value, json};

const CALLS: (&str, Limit) = ("mobile.crashes", Limit::per_minute(5, 60));
/// What a person did and the server failed at, told because they pressed "Report this problem".
const STEP: &str = "ActionFailed";
const BODY: usize = 64 * 1024;
/// Errors of one call, lines of one stack, and letters of one line.
const MOST: usize = 5;
const LINES: usize = 60;
const LINE: usize = 300;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/mobile/{org}/apps/{code}/crashes", post(told))
        .layer(DefaultBodyLimit::max(BODY))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Broken {
    /// The kind of error, such as `IllegalStateException`.
    name: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    stack: String,
    /// The route of the screen, without ids.
    #[serde(default)]
    screen: String,
    /// It ended the app; otherwise a screen did not open.
    #[serde(default)]
    fatal: bool,
    /// How often the same happened since the last start.
    #[serde(default)]
    times: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Told {
    /// The random text of the hello, to count phones.
    device: String,
    platform: String,
    version: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    os: String,
    errors: Vec<Broken>,
}

/// The letters of a class, a function, a file or a phone's name.
fn code_like(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_$.<>-#:+/()[], ;".contains(c)
}

/// A few letters of a name; whatever else was sent under it goes.
fn named(text: &str, most: usize) -> String {
    let text: String = text.trim().chars().filter(|c| code_like(*c)).collect();
    plain(&text).chars().take(most).collect()
}

/// The kind of an error: one word, never a sentence.
fn kind(text: &str) -> String {
    let word = text.split([':', ' ', '\n']).next().unwrap_or_default();
    let letters = word
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "._$".contains(*c));
    letters.take(120).collect()
}

/// A line of a stack: a place in the code as it is, a cause without its words, anything else not at all.
fn frame(line: &str) -> Option<String> {
    let line = line.trim();
    if let Some(cause) = line.strip_prefix("Caused by: ") {
        return Some(format!("Caused by: {}", kind(cause)));
    }
    let place = line.starts_with("at ") || (line.starts_with("... ") && line.ends_with(" more"));
    place.then(|| line.chars().filter(|c| code_like(*c)).take(LINE).collect())
}

/// Only a part of a route that is a plain word stays: ids and what somebody looked for do not.
fn route(text: &str) -> String {
    let path = text.split('?').next().unwrap_or_default();
    let word = |p: &str| {
        (1..=24).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
    };
    let parts = path.split('/').filter(|p| !p.is_empty()).take(8);
    let parts: Vec<&str> = parts.map(|p| if word(p) { p } else { ":id" }).collect();
    parts.join("/")
}

/// An error as the Logs portal takes it. What it has no field for stands on the first line of the stack.
fn passed_on(org: &str, app: &impl Get, t: &Told, e: &Broken) -> Value {
    let what = match (e.fatal, e.name.as_str()) {
        (true, _) => "ended the app",
        (_, STEP) => "a step failed and somebody reported it",
        _ => "a screen did not open",
    };
    let head = [
        format!("{} ({org}), {} app", app.s("name"), app.s("kind")),
        named(&t.model, 60),
        named(&t.os, 40),
        format!("{what}, {} times", e.times.clamp(1, 1000)),
    ];
    let head: Vec<String> = head.into_iter().filter(|p| !p.is_empty()).collect();
    let lines = e.stack.lines().filter_map(frame).take(LINES);
    let stack: Vec<String> = [head.join(" · ")].into_iter().chain(lines).collect();
    let message: String = plain(&e.message).chars().take(300).collect();
    json!({
        "name": kind(&e.name), "message": message, "stack": stack.join("\n"), "component": "phone app",
        "page": route(&e.screen), "release": t.version,
    })
}

async fn told(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, code)): Path<(String, String)>,
    Json(t): Json<Told>,
) -> ApiResult<StatusCode> {
    open(&st, &h, &org, CALLS).await?;
    let records = &st.records;
    let app = find(records, &org, "apps", json!({ "code": code })).await?;
    let app = app
        .into_iter()
        .next()
        .filter(|a| !a.s("code").is_empty())
        .ok_or_else(|| missing("This app"))?;
    if version(&t.version).is_none() {
        return Ok(StatusCode::ACCEPTED);
    }
    let errors: Vec<Value> = t
        .errors
        .iter()
        .take(MOST)
        .filter(|e| !kind(&e.name).is_empty())
        .map(|e| passed_on(&org, &app, &t, e))
        .collect();
    if !errors.is_empty() {
        let person = &fingerprint(&format!("{org}/{}/{}", app.id, t.device))[..24];
        let platform = if t.platform == "ios" {
            "ios"
        } else {
            "android"
        };
        tell(
            records,
            json!({ "errors": errors, "person": person, "platform": platform }),
        )
        .await?;
    }
    Ok(StatusCode::ACCEPTED)
}

/// They are about DashApp's software, so they travel under the organization `platform`, as every portal's errors do.
async fn tell(records: &Records, values: Value) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let data = json!({ "title": "Errors of a phone app", "values": values, "changed": [] });
    let ev = Envelope::new(
        "mobile.screen-errors.created",
        "mobile",
        "platform",
        "platform",
        0,
        data,
    );
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_keeps_places_and_no_words() {
        let kept = |line: &str| frame(line).unwrap_or_default();
        let at = "at cloud.dashapp.mobile.AppModel$start$1.invokeSuspend(AppModel.kt:112)";
        assert_eq!(kept(&format!("\t{at}")), at);
        let ios =
            "at 5   ComposeApp    0x104f3c2d8    kfun:cloud.dashapp.mobile.App#start(){} + 120";
        assert_eq!(kept(ios), ios.replace("{}", ""));
        assert_eq!(
            kept("Caused by: java.io.IOException: Asha 98765 43210"),
            "Caused by: java.io.IOException"
        );
        assert_eq!(kept("... 12 more"), "... 12 more");
        assert!(frame("IllegalStateException: my secret").is_none() && frame("").is_none());
    }

    #[test]
    fn a_route_keeps_only_plain_words() {
        assert_eq!(route("profile/edit"), "profile/edit");
        assert_eq!(route("/orders/a1b2?q=asha"), "orders/:id");
        assert_eq!(route("scan/ASHA"), "scan/:id");
        assert_eq!(route(""), "");
        assert_eq!(
            kind("java.lang.IllegalStateException: Asha"),
            "java.lang.IllegalStateException"
        );
    }
}
